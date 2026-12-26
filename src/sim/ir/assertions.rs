//! Assertions.

use super::*;

/// Severity level carried by a SystemVerilog runtime severity task.
///
/// The level stays in the owned IR so code generation cannot confuse an
/// executable `$error`/`$warning` with an elaboration diagnostic. `$fatal`
/// additionally carries its validated finish number on [`IrStmt::Severity`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrSeverityLevel {
    Info,
    Warning,
    Error,
    Fatal,
}

impl IrSeverityLevel {
    /// Whether this level terminates the current simulation.
    pub const fn is_fatal(self) -> bool {
        matches!(self, Self::Fatal)
    }
}

/// Who reports an [`IrStmt::Severity`](crate::sim::ir::IrStmt::Severity).
///
/// A user task names its `%m` scope in the runtime report and is reported
/// under the task's message id. A simulator-generated report is scope-less
/// at run time (the emitter passes an empty scope; the site still frames the
/// scope as context), which is how the runtime gives it a simulator id.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrSeverityOrigin {
    /// `$info`, `$warning`, `$error` or `$fatal` written in the design.
    Task,
    /// A run-time failure the simulator detects in the design (SIM-009). It
    /// sets the process exit status and uses `Error` (the run continues) or
    /// `Fatal` severity.
    RuntimeFailure,
    /// A run-time warning the simulator detects in the design (SIM-023); the
    /// run continues and the exit status is unchanged. `Warning` only.
    RuntimeWarning,
}

impl IrSeverityOrigin {
    /// Whether the runtime reports this origin without a `%m` scope.
    pub const fn is_simulator(self) -> bool {
        !matches!(self, Self::Task)
    }
}

/// Bounded assertion-control task family. The runtime accepts the standard
/// on/off/kill directives, the corresponding full `$assertcontrol` directive
/// and the six 2009 action controls (IEEE 1800-2009 20.12), which change only
/// which pass/fail actions execute.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrAssertionControlKind {
    On,
    Off,
    Kill,
    Control,
    PassOn,
    PassOff,
    FailOn,
    FailOff,
    NonvacuousOn,
    VacuousOff,
}

impl IrAssertionControlKind {
    /// Runtime `LLG_ASSERTION_CONTROL_*` enumerator for this task.
    pub(crate) fn runtime_name(self) -> &'static str {
        match self {
            Self::On => "LLG_ASSERTION_CONTROL_ON",
            Self::Off => "LLG_ASSERTION_CONTROL_OFF",
            Self::Kill => "LLG_ASSERTION_CONTROL_KILL",
            Self::Control => "LLG_ASSERTION_CONTROL_FULL",
            Self::PassOn => "LLG_ASSERTION_CONTROL_PASS_ON",
            Self::PassOff => "LLG_ASSERTION_CONTROL_PASS_OFF",
            Self::FailOn => "LLG_ASSERTION_CONTROL_FAIL_ON",
            Self::FailOff => "LLG_ASSERTION_CONTROL_FAIL_OFF",
            Self::NonvacuousOn => "LLG_ASSERTION_CONTROL_NONVACUOUS_ON",
            Self::VacuousOff => "LLG_ASSERTION_CONTROL_VACUOUS_OFF",
        }
    }
}

/// Immediate assertion flavor retained through lowering for runtime dispatch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrImmediateAssertionKind {
    Assert,
    Assume,
    Cover,
}

/// Concurrent assertion flavor retained through sampling and action dispatch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrConcurrentAssertionKind {
    Assert,
    Assume,
    Cover,
    /// `cover sequence` reports every match of an attempt, with
    /// multiplicity (IEEE 1800-2009 16.15.3), and never fails.
    CoverSequence,
    /// Procedural `expect` uses the same sampled property engine but arms a
    /// single assertion attempt and suspends its caller until the endpoint.
    Expect,
}

/// A cycle range used by one sequence transition. `None` for `max` is an
/// unbounded endpoint; no finite cutoff is introduced by the IR.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IrSequenceRange {
    pub min: u32,
    pub max: Option<u32>,
}

/// One labelled or epsilon edge in a lowered sequence automaton.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IrSequenceTransition {
    pub from: u32,
    pub to: u32,
    pub delay: IrSequenceRange,
    /// Optional sampled clock for this edge. `None` inherits the assertion's
    /// leading clock; a present value is the owned direct clocking event of a
    /// multiclocked sequence segment.
    pub clock_signal: Option<usize>,
    /// Edge qualifier for `clock_signal`; ignored when that clock is absent.
    pub clock_posedge: bool,
    /// Index into [`IrSequence::atoms`]. `None` is an epsilon edge.
    pub atom: Option<u32>,
    /// Start and length of the match-item range evaluated when this edge is
    /// consumed. A zero length means that the edge has no side effects.
    pub match_start: Option<u32>,
    pub match_count: u32,
    /// Enter or leave one dynamic first_match invocation. IDs are graph-local;
    /// zero is reserved by the runtime ABI. At most one action occurs per edge.
    pub enter_scope: Option<u32>,
    pub exit_scope: Option<u32>,
    /// Fork into, or leave one side of, a sequence join (index into
    /// [`IrSequence::joins`]). An edge carries at most one scope or join
    /// action.
    pub enter_join: Option<u32>,
    pub exit_join: Option<u32>,
}

/// Endpoint rule of one two-operand sequence join.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrSequenceJoinKind {
    /// `and`: a match ends at the later endpoint of one match per operand.
    And,
    /// `intersect` (and the `throughout`/`within` reductions): both operands
    /// end on the same clock tick.
    Intersect,
}

/// One immutable join plan. The enter edge forks a token into
/// `left_start` and `right_start` with per-side frames; each operand's
/// accept edge carries the matching `exit_join`. `*_empty` records whether
/// an operand admits the empty word, which for `and` counts as an operand
/// match ending before the fork tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IrSequenceJoin {
    pub kind: IrSequenceJoinKind,
    pub left_start: u32,
    pub right_start: u32,
    pub left_empty: bool,
    pub right_empty: bool,
}

/// Shape metadata for one local assertion variable. Storage is allocated per
/// active sequence attempt by the C runtime, never in the model's global
/// signal table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IrSequenceLocal {
    /// Owned declaration identity shared across an implication's two graphs.
    pub declaration: u64,
    pub width: u32,
    pub signed: bool,
    pub two_state: bool,
}

/// Thompson-style sequence automaton consumed by the sampled assertion
/// runtime. Atom expressions and local-formal initializers are evaluated
/// against the immutable sampled view; transitions retain every endpoint,
/// support unbounded ranges, and carry ordered match-item effect ranges.
#[derive(Clone, Debug, PartialEq)]
pub struct IrSequence {
    pub(in crate::sim) states: u32,
    pub(in crate::sim) start: u32,
    pub(in crate::sim) accept: u32,
    pub(in crate::sim) transitions: Vec<IrSequenceTransition>,
    pub(in crate::sim) atoms: Vec<IrExpr>,
    pub(in crate::sim) first_match: bool,
    pub(in crate::sim) first_match_states: Vec<u32>,
    pub(in crate::sim) locals: Vec<IrSequenceLocal>,
    pub(in crate::sim) match_items: Vec<IrExpr>,
    /// Per-attempt writes used to initialize local input formals before the
    /// first sampled atom. Each expression targets one sequence-local slot.
    pub(in crate::sim) initializers: Vec<IrExpr>,
    pub(in crate::sim) initializer_slots: Vec<u32>,
    pub(in crate::sim) admits_empty: bool,
    pub(in crate::sim) joins: Vec<IrSequenceJoin>,
    pub(in crate::sim) leading_clock: Option<usize>,
    pub(in crate::sim) leading_posedge: bool,
    pub(in crate::sim) trailing_clock: Option<usize>,
    pub(in crate::sim) trailing_posedge: bool,
}

impl IrSequence {
    // A sequence constructor keeps each validated graph component explicit;
    // grouping them into an untyped tuple would make the emission contract
    // harder to audit.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::sim) fn new(
        states: u32,
        start: u32,
        accept: u32,
        transitions: Vec<IrSequenceTransition>,
        atoms: Vec<IrExpr>,
        first_match: bool,
        first_match_states: Vec<u32>,
        locals: Vec<IrSequenceLocal>,
        match_items: Vec<IrExpr>,
        initializers: Vec<IrExpr>,
        initializer_slots: Vec<u32>,
        admits_empty: bool,
        joins: Vec<IrSequenceJoin>,
        leading_clock: Option<usize>,
        leading_posedge: bool,
        trailing_clock: Option<usize>,
        trailing_posedge: bool,
    ) -> Result<Self, IrValidationError> {
        validate_sequence_joins(states, &transitions, &joins)?;
        if states == 0 || start >= states || accept >= states {
            return Err(IrValidationError::new(
                "sequence.states",
                "sequence automaton has an invalid state endpoint",
            ));
        }
        for (index, transition) in transitions.iter().enumerate() {
            if transition.from >= states || transition.to >= states {
                return Err(IrValidationError::new(
                    format!("sequence.transitions[{index}]"),
                    "sequence transition state is out of bounds",
                ));
            }
            if let Some(atom) = transition.atom {
                if atom as usize >= atoms.len() {
                    return Err(IrValidationError::new(
                        format!("sequence.transitions[{index}].atom"),
                        "sequence atom index is out of bounds",
                    ));
                }
            }
            match (transition.match_start, transition.match_count) {
                (None, 0) => {}
                (Some(start), count) => {
                    let end = start.checked_add(count).ok_or_else(|| {
                        IrValidationError::new(
                            format!("sequence.transitions[{index}].match_count"),
                            "sequence match-item range overflows",
                        )
                    })?;
                    if end as usize > match_items.len() {
                        return Err(IrValidationError::new(
                            format!("sequence.transitions[{index}].match_start"),
                            "sequence match-item range is out of bounds",
                        ));
                    }
                }
                (None, _) => {
                    return Err(IrValidationError::new(
                        format!("sequence.transitions[{index}].match_count"),
                        "non-empty sequence match-item range has no start",
                    ));
                }
            }
            if transition
                .delay
                .max
                .is_some_and(|max| max < transition.delay.min)
            {
                return Err(IrValidationError::new(
                    format!("sequence.transitions[{index}].delay"),
                    "sequence delay range is inverted",
                ));
            }
        }
        if !first_match_states.is_empty() {
            return Err(IrValidationError::new(
                "sequence.first_match_states",
                "first_match requires scoped enter/exit transitions, not global endpoint states",
            ));
        }
        let mut scope_entries = std::collections::HashSet::new();
        let mut scope_exits = std::collections::HashSet::new();
        for transition in &transitions {
            if transition.enter_scope.is_some() && transition.exit_scope.is_some() {
                return Err(IrValidationError::new(
                    "sequence.scope",
                    "one edge cannot both enter and exit a scope",
                ));
            }
            for (scope, scopes) in [
                (transition.enter_scope, &mut scope_entries),
                (transition.exit_scope, &mut scope_exits),
            ] {
                if let Some(scope) = scope {
                    if scope == 0 {
                        return Err(IrValidationError::new(
                            "sequence.scope",
                            "scope identity zero is reserved",
                        ));
                    }
                    scopes.insert(scope);
                }
            }
        }
        if scope_entries != scope_exits {
            return Err(IrValidationError::new(
                "sequence.scope",
                "unpaired first_match scope",
            ));
        }
        let mut declarations = std::collections::HashSet::new();
        for (index, local) in locals.iter().enumerate() {
            if local.declaration == 0 || !declarations.insert(local.declaration) {
                return Err(IrValidationError::new(
                    format!("sequence.locals[{index}]"),
                    "invalid or duplicate local declaration identity",
                ));
            }
            if local.width == 0 {
                return Err(IrValidationError::new(
                    format!("sequence.locals[{index}].width"),
                    "local assertion variable must have a packed width",
                ));
            }
        }
        if locals.is_empty() && !initializers.is_empty() {
            return Err(IrValidationError::new(
                "sequence.initializers",
                "sequence local initializer has no local storage",
            ));
        }
        if initializer_slots.len() != initializers.len()
            || initializer_slots
                .iter()
                .any(|slot| *slot as usize >= locals.len())
        {
            return Err(IrValidationError::new(
                "sequence.initializer_slots",
                "invalid initializer local slot",
            ));
        }
        Ok(Self {
            initializer_slots,
            admits_empty,
            joins,
            leading_clock,
            leading_posedge,
            trailing_clock,
            trailing_posedge,
            states,
            start,
            accept,
            transitions,
            atoms,
            first_match,
            first_match_states,
            locals,
            match_items,
            initializers,
        })
    }

    pub fn states(&self) -> u32 {
        self.states
    }

    pub fn start(&self) -> u32 {
        self.start
    }

    pub fn accept(&self) -> u32 {
        self.accept
    }

    pub fn transitions(&self) -> &[IrSequenceTransition] {
        &self.transitions
    }

    pub fn atoms(&self) -> &[IrExpr] {
        &self.atoms
    }

    pub fn first_match(&self) -> bool {
        self.first_match
    }

    pub fn first_match_states(&self) -> &[u32] {
        &self.first_match_states
    }

    pub fn locals(&self) -> &[IrSequenceLocal] {
        &self.locals
    }

    pub fn match_items(&self) -> &[IrExpr] {
        &self.match_items
    }

    pub fn initializers(&self) -> &[IrExpr] {
        &self.initializers
    }

    pub fn joins(&self) -> &[IrSequenceJoin] {
        &self.joins
    }
}

/// Check the join table against the transition list: every join is forked by
/// exactly one edge, left by at least one edge, names in-bounds operand
/// starts, and no edge carries more than one scope/join action.
pub(in crate::sim) fn validate_sequence_joins(
    states: u32,
    transitions: &[IrSequenceTransition],
    joins: &[IrSequenceJoin],
) -> Result<(), IrValidationError> {
    let mut entered = vec![0u32; joins.len()];
    let mut exited = vec![false; joins.len()];
    for (index, transition) in transitions.iter().enumerate() {
        let actions = [
            transition.enter_scope.is_some(),
            transition.exit_scope.is_some(),
            transition.enter_join.is_some(),
            transition.exit_join.is_some(),
        ];
        if actions.iter().filter(|action| **action).count() > 1 {
            return Err(IrValidationError::new(
                format!("sequence.transitions[{index}]"),
                "one sequence edge carries more than one scope or join action",
            ));
        }
        for (join, enter) in [(transition.enter_join, true), (transition.exit_join, false)] {
            let Some(join) = join else { continue };
            let Some(slot) = joins.get(join as usize) else {
                return Err(IrValidationError::new(
                    format!("sequence.transitions[{index}].join"),
                    "sequence join index is out of bounds",
                ));
            };
            if enter {
                if transition.to != slot.left_start
                    || transition.atom.is_some()
                    || transition.delay.min != 0
                    || transition.delay.max != Some(0)
                {
                    return Err(IrValidationError::new(
                        format!("sequence.transitions[{index}].enter_join"),
                        "a join fork must be a zero-delay epsilon edge into its left operand",
                    ));
                }
                entered[join as usize] += 1;
            } else {
                exited[join as usize] = true;
            }
        }
    }
    for (index, join) in joins.iter().enumerate() {
        if join.left_start >= states || join.right_start >= states {
            return Err(IrValidationError::new(
                format!("sequence.joins[{index}]"),
                "sequence join operand state is out of bounds",
            ));
        }
        if entered[index] != 1 || !exited[index] {
            return Err(IrValidationError::new(
                format!("sequence.joins[{index}]"),
                "sequence join must have exactly one fork and an exit",
            ));
        }
    }
    Ok(())
}

/// Two-operand property connective (IEEE 1800-2009 16.13.3, 16.13.4,
/// 16.13.7). `Implies` and `Iff` are kept native rather than expanded, so
/// each operand is evaluated once per attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrPropertyBinaryOp {
    And,
    Or,
    Implies,
    Iff,
}

/// One node of a property program. Operand fields index earlier nodes of the
/// same [`IrProperty`], so a program is acyclic by construction and its root
/// is the last node. `atom` fields index [`IrProperty::atoms`] (sampled
/// Boolean expressions) and `sequence` fields index
/// [`IrProperty::sequences`]. Ranges count clock ticks from the tick at which
/// the node starts; `max: None` is `$`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrPropertyNode {
    /// A Boolean evaluated at the node's starting tick.
    Boolean {
        atom: u32,
    },
    /// `strong(r)` or `weak(r)` (16.13.1); `r` admits no empty match.
    Sequence {
        sequence: u32,
        strong: bool,
    },
    Not {
        operand: u32,
    },
    Binary {
        op: IrPropertyBinaryOp,
        left: u32,
        right: u32,
    },
    /// `r |-> p`, `r |=> p` or, with `followed_by`, `r #-# p` / `r #=# p`
    /// (16.13.6, 16.13.9).
    Implication {
        antecedent: u32,
        consequent: u32,
        overlapped: bool,
        followed_by: bool,
    },
    /// `if (b) p [else q]`; the case statement lowers to a chain of these
    /// (16.13.5, 16.13.16, F.3.4.3.5).
    If {
        condition: u32,
        then: u32,
        otherwise: Option<u32>,
    },
    /// `if (b) p [else q]` whose condition reads local variables (16.10):
    /// `condition` is a sequence whose single transition's atom is `b`,
    /// evaluated against the locals the node inherits.
    LocalIf {
        condition: u32,
        then: u32,
        otherwise: Option<u32>,
    },
    /// `nexttime[n] p` / `s_nexttime[n] p` (16.13.10).
    Nexttime {
        count: u32,
        strong: bool,
        operand: u32,
    },
    /// `always [m:n] p` / `s_always [m:n] p` (16.13.11).
    Always {
        min: u32,
        max: Option<u32>,
        strong: bool,
        operand: u32,
    },
    /// `eventually [m:n] p` / `s_eventually [m:n] p` (16.13.13).
    Eventually {
        min: u32,
        max: Option<u32>,
        strong: bool,
        operand: u32,
    },
    /// `p until q` and its strong (`s_until`) and overlapping (`until_with`)
    /// forms (16.13.12).
    Until {
        left: u32,
        right: u32,
        strong: bool,
        overlapping: bool,
    },
    /// `accept_on`/`reject_on` and their `sync_` forms (16.13.14).
    Abort {
        condition: u32,
        accept: bool,
        sync: bool,
        operand: u32,
    },
    /// A recursive property instance (16.13.17): evaluates node `target`,
    /// which may follow it, once the evaluation reaches it.
    Call {
        target: u32,
    },
}

impl IrPropertyNode {
    fn operands(&self) -> [Option<u32>; 2] {
        match *self {
            Self::Boolean { .. } | Self::Sequence { .. } | Self::Call { .. } => [None, None],
            Self::Not { operand }
            | Self::Nexttime { operand, .. }
            | Self::Always { operand, .. }
            | Self::Eventually { operand, .. }
            | Self::Abort { operand, .. } => [Some(operand), None],
            Self::Binary { left, right, .. } | Self::Until { left, right, .. } => {
                [Some(left), Some(right)]
            }
            Self::Implication { consequent, .. } => [Some(consequent), None],
            Self::If {
                then, otherwise, ..
            }
            | Self::LocalIf {
                then, otherwise, ..
            } => [Some(then), otherwise],
        }
    }
}

/// A property program evaluated per attempt by the runtime property engine.
/// Assertions whose property is a plain sequence, a one-cycle Boolean form
/// or a sequence implication keep the dedicated predicate/sequence paths;
/// every other property operator is evaluated through this table.
#[derive(Clone, Debug, PartialEq)]
pub struct IrProperty {
    pub(in crate::sim) nodes: Vec<IrPropertyNode>,
    pub(in crate::sim) sequences: Vec<IrSequence>,
    pub(in crate::sim) atoms: Vec<IrExpr>,
    /// Clocks of a multiclocked program (16.14.2), the assertion's leading
    /// clock first, including every sequence transition clock. Empty for a
    /// singly clocked program, whose nodes all use the leading clock.
    pub(in crate::sim) clocks: Vec<IrPropertyClock>,
    /// Index into `clocks` of each node's clock; empty with `clocks`.
    pub(in crate::sim) node_clocks: Vec<u32>,
}

/// One clock of a multiclocked property program: a packed signal edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IrPropertyClock {
    pub(in crate::sim) signal: usize,
    pub(in crate::sim) posedge: bool,
}

impl IrPropertyClock {
    pub fn signal(&self) -> usize {
        self.signal
    }

    pub fn posedge(&self) -> bool {
        self.posedge
    }
}

impl IrProperty {
    /// A program whose nodes run on the listed clocks (`node_clocks` per
    /// node); empty `clocks` is a singly clocked program.
    pub(in crate::sim) fn new_clocked(
        nodes: Vec<IrPropertyNode>,
        sequences: Vec<IrSequence>,
        atoms: Vec<IrExpr>,
        clocks: Vec<IrPropertyClock>,
        node_clocks: Vec<u32>,
    ) -> Result<Self, IrValidationError> {
        let property = Self {
            nodes,
            sequences,
            atoms,
            clocks,
            node_clocks,
        };
        property.validate_shape()?;
        Ok(property)
    }

    pub fn clocks(&self) -> &[IrPropertyClock] {
        &self.clocks
    }

    pub fn node_clocks(&self) -> &[u32] {
        &self.node_clocks
    }

    pub fn nodes(&self) -> &[IrPropertyNode] {
        &self.nodes
    }

    pub fn sequences(&self) -> &[IrSequence] {
        &self.sequences
    }

    pub fn atoms(&self) -> &[IrExpr] {
        &self.atoms
    }

    /// The root is the last node; operands always precede their users.
    pub fn root(&self) -> u32 {
        self.nodes.len().saturating_sub(1) as u32
    }

    /// Index and range checks that need no model context.
    pub(in crate::sim) fn validate_shape(&self) -> Result<(), IrValidationError> {
        if self.nodes.is_empty() {
            return Err(IrValidationError::new(
                "property.nodes",
                "property program has no nodes",
            ));
        }
        if u32::try_from(self.nodes.len()).is_err() {
            return Err(IrValidationError::new(
                "property.nodes",
                "property program has too many nodes",
            ));
        }
        if self.clocks.is_empty() != self.node_clocks.is_empty()
            || (!self.clocks.is_empty() && self.node_clocks.len() != self.nodes.len())
            || self
                .node_clocks
                .iter()
                .any(|clock| *clock as usize >= self.clocks.len())
        {
            return Err(IrValidationError::new(
                "property.node_clocks",
                "every node of a multiclocked property names one of its clocks",
            ));
        }
        for (index, node) in self.nodes.iter().enumerate() {
            let path = format_args!("property.nodes[{index}]");
            for operand in node.operands().into_iter().flatten() {
                if operand as usize >= index {
                    return Err(IrValidationError::new(
                        path,
                        "property operand must precede its user",
                    ));
                }
            }
            if let IrPropertyNode::Call { target } = *node {
                if target as usize >= self.nodes.len()
                    || matches!(self.nodes[target as usize], IrPropertyNode::Call { .. })
                {
                    return Err(IrValidationError::new(
                        path,
                        "a recursive property instance must name an operator node",
                    ));
                }
            }
            let atom = match *node {
                IrPropertyNode::Boolean { atom } => Some(atom),
                IrPropertyNode::If { condition, .. } | IrPropertyNode::Abort { condition, .. } => {
                    Some(condition)
                }
                _ => None,
            };
            if atom.is_some_and(|atom| atom as usize >= self.atoms.len()) {
                return Err(IrValidationError::new(
                    path,
                    "property atom index is out of bounds",
                ));
            }
            let sequence = match *node {
                IrPropertyNode::Sequence { sequence, .. } => Some(sequence),
                IrPropertyNode::Implication { antecedent, .. } => Some(antecedent),
                IrPropertyNode::LocalIf { condition, .. } => Some(condition),
                _ => None,
            };
            if sequence.is_some_and(|sequence| sequence as usize >= self.sequences.len()) {
                return Err(IrValidationError::new(
                    path,
                    "property sequence index is out of bounds",
                ));
            }
            match *node {
                IrPropertyNode::LocalIf { condition, .. } => {
                    let condition = &self.sequences[condition as usize];
                    if condition
                        .transitions
                        .first()
                        .and_then(|transition| transition.atom)
                        .is_none()
                    {
                        return Err(IrValidationError::new(
                            path,
                            "a local if condition is the atom of its sequence's first transition",
                        ));
                    }
                }
                IrPropertyNode::Sequence { sequence, .. } => {
                    if self.sequences[sequence as usize].admits_empty {
                        return Err(IrValidationError::new(
                            path,
                            "a sequence property must not admit an empty match",
                        ));
                    }
                }
                IrPropertyNode::Always {
                    min, max, strong, ..
                }
                | IrPropertyNode::Eventually {
                    min, max, strong, ..
                } => {
                    if max.is_some_and(|max| max < min) {
                        return Err(IrValidationError::new(path, "property range is inverted"));
                    }
                    let weak_eventually =
                        matches!(node, IrPropertyNode::Eventually { .. }) && !strong;
                    let strong_always = matches!(node, IrPropertyNode::Always { .. }) && strong;
                    if max.is_none() && (weak_eventually || strong_always) {
                        return Err(IrValidationError::new(
                            path,
                            "s_always and weak eventually require a bounded range",
                        ));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// One lowered concurrent assertion instance.
///
/// The property itself is intentionally not represented as an ordinary
/// statement. Its sampled expression callbacks run in Observed, while its
/// optional action processes are dispatched in Reactive by the runtime. The
/// identity is the owned semantic assertion node, not a generated C name.
#[derive(Clone, Debug, PartialEq)]
pub struct IrAssertion {
    pub(in crate::sim) identity: u64,
    /// HDL instance path that owns the assertion. Assertion-control scopes
    /// match this path and its labelled descendants at runtime.
    pub(in crate::sim) scope: String,
    pub(in crate::sim) label: String,
    pub(in crate::sim) location: String,
    pub(in crate::sim) kind: IrConcurrentAssertionKind,
    pub(in crate::sim) clock_signal: usize,
    pub(in crate::sim) posedge: bool,
    pub(in crate::sim) disable_signal: Option<usize>,
    pub(in crate::sim) antecedent: Option<IrExpr>,
    pub(in crate::sim) consequent: Option<IrExpr>,
    pub(in crate::sim) antecedent_sequence: Option<IrSequence>,
    pub(in crate::sim) consequent_sequence: Option<IrSequence>,
    /// Property program for operators outside the predicate and sequence
    /// implication forms. When present, the four fields above are empty.
    pub(in crate::sim) property: Option<IrProperty>,
    pub(in crate::sim) overlapped: bool,
    /// Optional accept_on/reject_on control. The expression is evaluated
    /// asynchronously for ordinary forms and in the assertion's sampled
    /// domain for the synchronous variants.
    pub(in crate::sim) abort_condition: Option<IrExpr>,
    pub(in crate::sim) abort_reject: bool,
    pub(in crate::sim) abort_sync: bool,
    /// Sampled clock whose gate is the leading clock's `iff` condition; the
    /// leading clock ticks only while it holds (IEEE 1800-2009 9.4.2.3).
    pub(in crate::sim) clock_gate: Option<usize>,
    /// The assertion is the whole body of an `initial` procedure: its one
    /// queued instance begins a single evaluation attempt at the first
    /// leading clock event (IEEE 1800-2009 16.15.6, F.5.3.1).
    pub(in crate::sim) single_attempt: bool,
    /// Index of a procedural concurrent assertion (IEEE 1800-2009 16.15.6),
    /// dense from zero in assertion-table order: its attempts begin only for
    /// instances that [`super::IrStmt::QueueProceduralAssertion`] queued and
    /// that matured, never on a leading clock event alone.
    pub(in crate::sim) procedural: Option<u32>,
    pub(in crate::sim) pass_action: Option<String>,
    pub(in crate::sim) fail_action: Option<String>,
    /// Present when this entry is a sequence endpoint rather than an
    /// assertion statement (see [`IrAssertionEndpoint`]).
    pub(in crate::sim) endpoint: Option<IrAssertionEndpoint>,
    /// Present when the assertion calls global clocking future sampled value
    /// functions (see [`IrAssertionFuture`]).
    pub(in crate::sim) future: Option<IrAssertionFuture>,
}

/// Deferred evaluation of an assertion with global clocking future sampled
/// value functions (IEEE 1800-2009 16.9.4). Every clock event is evaluated at
/// the first tick of the global sampled clock `clock` strictly after it. Its
/// expressions read the values they need from their event's time step through
/// [`super::IrSampledFunc::Captured`] calls and the future status functions,
/// numbered by capture slot below `slots`; the argument of each such call is
/// evaluated into its slot when the event occurs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IrAssertionFuture {
    pub(in crate::sim) clock: usize,
    pub(in crate::sim) slots: u32,
}

impl IrAssertionFuture {
    pub fn clock(&self) -> usize {
        self.clock
    }

    pub fn slots(&self) -> u32 {
        self.slots
    }
}

/// A sequence endpoint: a hidden cover of every match of one sequence
/// instance, observed through `.triggered`, `.matched` and `@(seq)` (IEEE
/// 1800-2009 16.9.11, 16.14.5-16.14.6, 9.4.2.4, 9.4.4). It has no actions and
/// no counters. Each match triggers `event` in the Observed region and latches
/// `.matched` for each destination clock in `matched_clocks`, indexed by the
/// slot a [`super::IrRuntimeQuery::SequenceMatched`] query names. `index`
/// numbers endpoints from zero in assertion-table order.
#[derive(Clone, Debug, PartialEq)]
pub struct IrAssertionEndpoint {
    pub(in crate::sim) index: u32,
    pub(in crate::sim) event: usize,
    pub(in crate::sim) matched_clocks: Vec<(usize, bool)>,
}

impl IrAssertionEndpoint {
    pub(in crate::sim) fn new(index: u32, event: usize) -> Self {
        Self {
            index,
            event,
            matched_clocks: Vec::new(),
        }
    }

    pub fn index(&self) -> u32 {
        self.index
    }

    pub fn event(&self) -> usize {
        self.event
    }

    /// Destination clocks of `.matched` (signal, posedge), by slot.
    pub fn matched_clocks(&self) -> &[(usize, bool)] {
        &self.matched_clocks
    }

    /// The `.matched` slot of destination clock `clock`, added on first use.
    pub(in crate::sim) fn matched_slot(&mut self, clock: (usize, bool)) -> Result<u32, String> {
        let slot = match self.matched_clocks.iter().position(|known| *known == clock) {
            Some(slot) => slot,
            None => {
                self.matched_clocks.push(clock);
                self.matched_clocks.len() - 1
            }
        };
        u32::try_from(slot)
            .map_err(|_| "sequence endpoint has too many `.matched` clocks".to_owned())
    }
}

impl IrAssertion {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::sim) fn new(
        identity: u64,
        scope: String,
        label: String,
        location: String,
        kind: IrConcurrentAssertionKind,
        clock_signal: usize,
        posedge: bool,
        disable_signal: Option<usize>,
        antecedent: Option<IrExpr>,
        consequent: IrExpr,
        overlapped: bool,
        pass_action: Option<String>,
        fail_action: Option<String>,
    ) -> Self {
        Self {
            identity,
            scope,
            label,
            location,
            kind,
            clock_signal,
            posedge,
            disable_signal,
            antecedent,
            consequent: Some(consequent),
            antecedent_sequence: None,
            consequent_sequence: None,
            property: None,
            overlapped,
            abort_condition: None,
            clock_gate: None,
            single_attempt: false,
            procedural: None,
            abort_reject: false,
            abort_sync: false,
            pass_action,
            fail_action,
            endpoint: None,
            future: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::sim) fn new_sequence(
        identity: u64,
        scope: String,
        label: String,
        location: String,
        kind: IrConcurrentAssertionKind,
        clock_signal: usize,
        posedge: bool,
        disable_signal: Option<usize>,
        antecedent: Option<IrSequence>,
        consequent: IrSequence,
        overlapped: bool,
        pass_action: Option<String>,
        fail_action: Option<String>,
    ) -> Self {
        Self {
            identity,
            scope,
            label,
            location,
            kind,
            clock_signal,
            posedge,
            disable_signal,
            antecedent: None,
            consequent: None,
            antecedent_sequence: antecedent,
            consequent_sequence: Some(consequent),
            property: None,
            overlapped,
            abort_condition: None,
            clock_gate: None,
            single_attempt: false,
            procedural: None,
            abort_reject: false,
            abort_sync: false,
            pass_action,
            fail_action,
            endpoint: None,
            future: None,
        }
    }

    /// An assertion evaluated by the runtime property engine.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::sim) fn new_property(
        identity: u64,
        scope: String,
        label: String,
        location: String,
        kind: IrConcurrentAssertionKind,
        clock_signal: usize,
        posedge: bool,
        disable_signal: Option<usize>,
        property: IrProperty,
        pass_action: Option<String>,
        fail_action: Option<String>,
    ) -> Self {
        Self {
            identity,
            scope,
            label,
            location,
            kind,
            clock_signal,
            posedge,
            disable_signal,
            antecedent: None,
            consequent: None,
            antecedent_sequence: None,
            consequent_sequence: None,
            property: Some(property),
            overlapped: true,
            abort_condition: None,
            clock_gate: None,
            single_attempt: false,
            procedural: None,
            abort_reject: false,
            abort_sync: false,
            pass_action,
            fail_action,
            endpoint: None,
            future: None,
        }
    }

    pub fn identity(&self) -> u64 {
        self.identity
    }

    pub fn scope(&self) -> &str {
        &self.scope
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn location(&self) -> &str {
        &self.location
    }

    pub fn kind(&self) -> IrConcurrentAssertionKind {
        self.kind
    }

    pub fn clock_signal(&self) -> usize {
        self.clock_signal
    }

    pub fn posedge(&self) -> bool {
        self.posedge
    }

    pub fn disable_signal(&self) -> Option<usize> {
        self.disable_signal
    }

    pub fn antecedent(&self) -> Option<&IrExpr> {
        self.antecedent.as_ref()
    }

    pub fn consequent(&self) -> Option<&IrExpr> {
        self.consequent.as_ref()
    }

    pub fn antecedent_sequence(&self) -> Option<&IrSequence> {
        self.antecedent_sequence.as_ref()
    }

    pub fn consequent_sequence(&self) -> Option<&IrSequence> {
        self.consequent_sequence.as_ref()
    }

    pub fn property(&self) -> Option<&IrProperty> {
        self.property.as_ref()
    }

    pub fn overlapped(&self) -> bool {
        self.overlapped
    }

    pub fn abort_condition(&self) -> Option<&IrExpr> {
        self.abort_condition.as_ref()
    }

    pub fn abort_reject(&self) -> bool {
        self.abort_reject
    }

    pub fn abort_sync(&self) -> bool {
        self.abort_sync
    }

    /// Whether an asynchronous `accept_on`/`reject_on` (16.13.14) controls the
    /// assertion or a node of its property: the runtime then re-evaluates its
    /// condition after every changing write (`assertion_abort_condition_changed`).
    pub fn asynchronous_abort(&self) -> bool {
        (self.abort_condition.is_some() && !self.abort_sync)
            || self.property.as_ref().is_some_and(|property| {
                property
                    .nodes()
                    .iter()
                    .any(|node| matches!(node, IrPropertyNode::Abort { sync: false, .. }))
            })
    }

    /// Attach one validated accept_on/reject_on control to the assertion.
    /// The lowering layer rejects nested controls before calling this method,
    /// so a boolean flag is sufficient in the execution IR.
    pub(in crate::sim) fn with_abort_control(
        mut self,
        condition: IrExpr,
        reject: bool,
        sync: bool,
    ) -> Self {
        self.abort_condition = Some(condition);
        self.abort_reject = reject;
        self.abort_sync = sync;
        self
    }

    pub fn clock_gate(&self) -> Option<usize> {
        self.clock_gate
    }

    /// Gate the leading clock by the `iff` condition interned as sampled
    /// clock `clock`, whose gate callback reads current values at the edge.
    pub(in crate::sim) fn with_clock_gate(mut self, clock: usize) -> Self {
        self.clock_gate = Some(clock);
        self
    }

    pub fn single_attempt(&self) -> bool {
        self.single_attempt
    }

    /// The procedural assertion index, when this is a procedural concurrent
    /// assertion (IEEE 1800-2009 16.15.6).
    pub fn procedural(&self) -> Option<u32> {
        self.procedural
    }

    pub fn endpoint(&self) -> Option<&IrAssertionEndpoint> {
        self.endpoint.as_ref()
    }

    pub(in crate::sim) fn endpoint_mut(&mut self) -> Option<&mut IrAssertionEndpoint> {
        self.endpoint.as_mut()
    }

    /// Make this cover of every match the sequence endpoint `endpoint`.
    pub(in crate::sim) fn with_endpoint(mut self, endpoint: IrAssertionEndpoint) -> Self {
        self.endpoint = Some(endpoint);
        self
    }

    pub fn future(&self) -> Option<&IrAssertionFuture> {
        self.future.as_ref()
    }

    /// Whether a compiled per-clock batch can begin the assertion's attempts:
    /// an `assert` or `assume` of a predicate property (an optional
    /// antecedent, `|->` or `|=>`, and a consequent) with no pass action,
    /// sequence, property program, accept/reject control, clock gate, or
    /// single-attempt, procedural, end-point or future role, whose predicates
    /// are [`batchable_predicate`]s. Such an attempt shows nothing but its
    /// vacuity count unless it fails or a `|=>` attempt lives on, and those go
    /// on in the predicate engine with the values the batch evaluated. A
    /// cover always has a pass action (its statement, even a null one).
    pub(in crate::sim) fn batchable(&self) -> bool {
        matches!(
            self.kind,
            IrConcurrentAssertionKind::Assert | IrConcurrentAssertionKind::Assume
        ) && self.antecedent_sequence.is_none()
            && self.consequent_sequence.is_none()
            && self.property.is_none()
            && self.pass_action.is_none()
            && self.abort_condition.is_none()
            && self.clock_gate.is_none()
            && !self.single_attempt
            && self.procedural.is_none()
            && self.endpoint.is_none()
            && self.future.is_none()
            && self.consequent.as_ref().is_some_and(batchable_predicate)
            && self.antecedent.as_ref().is_none_or(batchable_predicate)
    }

    /// Whether every evaluation attempt passes at its first tick with
    /// nothing but result counters and callbacks to show for it: an `assert`
    /// or `assume` whose whole property is a constant that is true, with no
    /// pass action. Its attempts succeed nonvacuously, so no vacuity is
    /// counted and no fail action runs; a disabled attempt runs no action
    /// (IEEE 1800-2009 16.15.1). An accept/reject control, a procedural,
    /// single-attempt, future or end-point role keeps it evaluated.
    pub(in crate::sim) fn attempts_pass_unseen(&self) -> bool {
        matches!(
            self.kind,
            IrConcurrentAssertionKind::Assert | IrConcurrentAssertionKind::Assume
        ) && self.antecedent.is_none()
            && self.antecedent_sequence.is_none()
            && self.consequent_sequence.is_none()
            && self.property.is_none()
            && self.pass_action.is_none()
            && self.abort_condition.is_none()
            && !self.single_attempt
            && self.procedural.is_none()
            && self.endpoint.is_none()
            && self.future.is_none()
            && matches!(
                self.consequent.as_ref().map(|expression| &expression.kind),
                Some(IrExprKind::Const(constant)) if constant.truthy()
            )
    }

    /// Every expression the assertion evaluates at its clock events, in a
    /// fixed order: the abort condition, the predicates, then each
    /// sequence's atoms, match items and initializers, then the property
    /// atoms and the property's sequences.
    pub(in crate::sim) fn expressions(&self) -> Vec<&IrExpr> {
        fn sequence<'a>(out: &mut Vec<&'a IrExpr>, graph: &'a IrSequence) {
            out.extend(graph.atoms.iter());
            out.extend(graph.match_items.iter());
            out.extend(graph.initializers.iter());
        }
        let mut out = Vec::new();
        out.extend(self.abort_condition.iter());
        out.extend(self.antecedent.iter());
        out.extend(self.consequent.iter());
        for graph in [&self.antecedent_sequence, &self.consequent_sequence]
            .into_iter()
            .flatten()
        {
            sequence(&mut out, graph);
        }
        if let Some(property) = &self.property {
            out.extend(property.atoms.iter());
            for graph in &property.sequences {
                sequence(&mut out, graph);
            }
        }
        out
    }

    /// Mutable form of [`Self::expressions`], in the same order.
    pub(in crate::sim) fn expressions_mut(&mut self) -> Vec<&mut IrExpr> {
        fn sequence<'a>(out: &mut Vec<&'a mut IrExpr>, graph: &'a mut IrSequence) {
            out.extend(graph.atoms.iter_mut());
            out.extend(graph.match_items.iter_mut());
            out.extend(graph.initializers.iter_mut());
        }
        let mut out = Vec::new();
        out.extend(self.abort_condition.iter_mut());
        out.extend(self.antecedent.iter_mut());
        out.extend(self.consequent.iter_mut());
        for graph in [&mut self.antecedent_sequence, &mut self.consequent_sequence]
            .into_iter()
            .flatten()
        {
            sequence(&mut out, graph);
        }
        if let Some(property) = &mut self.property {
            out.extend(property.atoms.iter_mut());
            for graph in &mut property.sequences {
                sequence(&mut out, graph);
            }
        }
        out
    }

    pub fn pass_action(&self) -> Option<&str> {
        self.pass_action.as_deref()
    }

    pub fn fail_action(&self) -> Option<&str> {
        self.fail_action.as_deref()
    }
}

/// Whether a concurrent assertion predicate can be evaluated by a compiled
/// batch ([`IrAssertion::batchable`]): a packed value built only from
/// constants, signals, fixed array elements, operators, selects, conversions
/// and the sampled value and bit query functions. Such an expression reads
/// sampled values, sampled histories and storage that no process writes
/// during the Observed region, and reports nothing, so evaluating it once
/// ahead of the region's visits in registration order gives the value each
/// visit would read. Any other form (calls, containers, objects, end-point
/// and runtime queries, saved procedural values) keeps its assertion in the
/// predicate engine.
pub(in crate::sim) fn batchable_predicate(expression: &IrExpr) -> bool {
    expression.width != 0 && batchable_expression(expression)
}

fn batchable_expression(expression: &IrExpr) -> bool {
    match &expression.kind {
        IrExprKind::Const(_) | IrExprKind::SigRead(_) | IrExprKind::Fill(_) => true,
        IrExprKind::Bin { a, b, .. } | IrExprKind::RealBin { a, b, .. } => {
            batchable_expression(a) && batchable_expression(b)
        }
        IrExprKind::Un { a, .. }
        | IrExprKind::RealUn { a, .. }
        | IrExprKind::CastToPacked { a }
        | IrExprKind::CastToReal { a, .. }
        | IrExprKind::Resize { a }
        | IrExprKind::Convert { a }
        | IrExprKind::ToTwoState { a } => batchable_expression(a),
        IrExprKind::Mux { sel, a, b } => {
            batchable_expression(sel) && batchable_expression(a) && batchable_expression(b)
        }
        IrExprKind::Concat { parts }
        | IrExprKind::Replicate { parts, .. }
        | IrExprKind::Predicate { clauses: parts } => parts.iter().all(batchable_expression),
        IrExprKind::BitSel { base, idx } => batchable_expression(base) && batchable_expression(idx),
        IrExprKind::PartSel { base, .. } => batchable_expression(base),
        IrExprKind::ArrayRead {
            indices, elem_sel, ..
        } => {
            let mut selects = true;
            elem_sel.expressions(&mut |select| selects &= batchable_expression(select));
            selects && indices.iter().all(batchable_expression)
        }
        IrExprKind::IdxPartSel {
            base,
            base_idx,
            width_expr,
            ..
        } => {
            batchable_expression(base)
                && batchable_expression(base_idx)
                && batchable_expression(width_expr)
        }
        IrExprKind::Inside { value, items } => {
            batchable_expression(value)
                && items.iter().all(|item| match item {
                    IrInsideItem::Value(item) => batchable_expression(item),
                    IrInsideItem::Range { low, high } => {
                        batchable_expression(low) && batchable_expression(high)
                    }
                    IrInsideItem::OpenRange { low, high } => {
                        low.iter().chain(high.iter()).all(batchable_expression)
                    }
                    _ => false,
                })
        }
        IrExprKind::SysFunc(function) => match &**function {
            IrSysFunc::Sampled(call) => {
                matches!(
                    call.kind,
                    IrSampledFunc::Sampled
                        | IrSampledFunc::Rose
                        | IrSampledFunc::Fell
                        | IrSampledFunc::Stable
                        | IrSampledFunc::Changed
                        | IrSampledFunc::Past
                ) && batchable_expression(&call.argument)
            }
            IrSysFunc::BitQuery { arg, .. } | IrSysFunc::Clog2(arg) | IrSysFunc::Bits(arg) => {
                batchable_expression(arg)
            }
            _ => false,
        },
        _ => false,
    }
}
