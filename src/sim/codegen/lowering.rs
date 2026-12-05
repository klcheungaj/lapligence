//! codegen — lower a Slang-backed, owned semantic database to a C11 model for
//! the `llg` runtime (`crate::sim::rt`).
//!
//! # Pipeline
//!
//! [`generate`] accepts the owned design database ([`crate::core::db::Db`]),
//! forms the semantic and executable IR layers, and emits one C file
//! (`model.c`). Compiled together with `llg_rt.c`, `llg_co.c`, and
//! `llg_random.c`, the model is a standalone simulator executable:
//!
//! - every packed scalar signal becomes a global `sv4_t G_<instance path>_<name>`
//!   (path dots become underscores), using its variable or net defaults; procedural scalar
//!   real/shortreal signals use `double` storage and typed dependency markers; every unpacked array of packed
//!   elements becomes a flat `sv4_t G_<path>_<name>[N]` (product of the
//!   dimension sizes) with
//!   indexed access lowered to guarded element reads/writes (out-of-range or
//!   unknown indices read X / no-op) and declaration initializers. Array
//!   patterns and scalar variable initializers are applied in `main()` before
//!   any process runs; true-net declaration assignments use the same
//!   event-driven processes as explicit continuous assignments;
//! - every parameter becomes an inline packed or real constant (`SV4_*` up to
//!   64 packed bits, `sv4_from_limbs` beyond — see [`emit_const`]) whose values
//!   come from the database, resolved through `core::elab::Resolver`; the
//!   parameter object's own value is stale for overridden parameters);
//! - every process becomes a stackless coroutine function `p_<path>_<n>`
//!   (including processes inside generate scopes, named by their gen-scope
//!   path): `initial` returns `LLG_CO_DONE`; ordinary `always` loops check the
//!   runtime budget on zero-time back-edges;
//! - every `fork … join` statement becomes a fork group: each branch is its
//!   own coroutine function (`p_<path>_fork_<n>_b<k>`) spawned with
//!   `llg_fork` and joined per `join_kind` (join / join_any / join_none);
//!   suspending joins and waits lower to one-shot `llg_arm_*` operations;
//! - every continuous assignment becomes a comb process that evaluates at
//!   spawn and re-evaluates when any signal its RHS reads changes
//!   (a stackless wait arm over the RHS read set — Verilator-style semantics);
//! - every structural builtin gate (`and`/`or`/`nand`/`nor`/`xor`/`xnor`,
//!   `buf`/`not`, `bufif0/1`, `notif0/1`, `pullup`/`pulldown`) becomes ONE
//!   comb process shaped exactly like a continuous assignment: evaluate at
//!   spawn, then re-evaluate when any input-terminal signal changes and
//!   write the output terminal with a whole-signal blocking write.
//!   N-input gates reduce left-to-right; nand/nor/xnor negate after the
//!   full reduce; enable gates normalize the passing arm with `data|data`
//!   (per-bit z→x, LRM 1364-1995 §7.4 Table 7-5: an enabled gate acts like
//!   buf/not) and lower to `sv4_mux(en, data|data, Z)` /
//!   `sv4_mux(en, Z, ~(data|data))`; pullup/pulldown are constant RunOnce
//!   drivers; gate delays `#D` capture transition-specific values in the
//!   active-region inertial scheduler without suspending the comb evaluator.
//!   Combinational UDPs evaluate their owned 0/1/x/?/b tables with runtime Z
//!   matching x. Switch/transistor primitives, sequential or edge-sensitive
//!   UDPs, and charge-strength forms are rejected at lowering time; illegal vector
//!   strengths, unsupported dynamic resolved-net targets, and unequal-width
//!   gate terminals remain explicit boundaries;
//! - every child-instance port pair gets a link process copying the parent
//!   side to the child side (inputs) or the child side to the parent side
//!   (outputs) whenever the source changes, except where sharing is exact:
//!   the sink then aliases the source's storage (`collection/port_aliases.rs`
//!   for variables, decisions A21-D1 and A21-D3; `collection/nets/port_sinks.rs`
//!   for a `wire` sink only its port drives, merged with its source, A21-D2),
//!   or where its sink would differ from its source: a net sink with drivers
//!   of its own or a type of its own then merges with its source like an
//!   inout connection (`collection/nets/port_merges.rs`, A21-D4); a port
//!   between nets of different widths joins the bits both sides have once a
//!   strength reader names its sink (T1-D13);
//! - every inout port collapses its parent + child nets into ONE resolved
//!   simulated net (`llg_net_t`, LRM §23.3.3.7): each member net gets a
//!   driver slot, whole-signal writes lower to `llg_net_write`, and every
//!   read goes through the shared resolution cell with each driver's strength
//!   endpoints. Inout ports emit no link; unsupported groups reject code
//!   generation rather than silently disconnecting their members;
//! - clocking input/inout members allocate owned sampled storage, while
//!   output/inout synchronous drives capture values and enqueue Re-NBA updates
//!   after their constant output skew. `##N` waits repeat the resolved default
//!   clocking event, so irregular clocks are counted by edges rather than by
//!   an assumed period;
//! - interface ports use the actual interface instance's resolved storage;
//!   scope/modport connection metadata is consumed during elaboration, not
//!   executed as a value expression or copied through per-port storage;
//! - `main()` initializes the runtime, spawns every process in a deterministic
//!   order (continuous drivers, links, always/initial, then
//!   always_comb/always_latch), registers every final block,
//!   runs the scheduler, then executes the finals phase (`llg_rt_run_finals`)
//!   after the scheduler exits ($finish / deadlock / no future events).
//!
//! # Supported / rejected constructs
//!
//! Supported statements: `begin`, `if`/`if-else`, blocking and non-blocking
//! assignment (whole signal, bit-select, part-select and indexed-part-select
//! LHS, plus array-element LHS with element bit/part-selects),
//! procedural continuous assignment/deassignment (`assign x = e;` /
//! `deassign x;`, one enable-guarded process per site — see below),
//! `@(...)` event control with edge or plain sensitivity (or-lists),
//! `@*`/`always_comb` (distinct implicit sensitivity rules with typed
//! dependencies), `#delay`, `case`/
//! `casez`/`casex` (casez/casex match per LRM 12.5.1 wildcards), `for`/
//! `while`/`repeat`/`forever`, `wait (cond)` (level-sensitive blocking:
//! re-evaluates the condition on changes of its read signals, then runs the
//! body once), function/task calls (functions and delay-free
//! tasks become C functions with a recursion depth guard; delay-bearing tasks
//! are inlined at their call sites; defaults — including defaults referencing
//! earlier formals — are supported), `fork … join`/`join_any`/`join_none` (named
//! forks included), `wait fork;`, `disable fork;`, bounded process-handle
//! control (`process::self()`, `status()`, `kill()`, `suspend()`, `resume()`,
//! and `await()`), `$display`/`$write` and
//! their b/o/h variants, `$monitor`/`$monitoron`/`$monitoroff`/`$strobe` and
//! their b/o/h variants, `$finish`, and the typed severity tasks
//! `$info`/`$warning`/`$error`/`$fatal`.  Supported
//! processes include `final begin … end` blocks (SV 1800-2005 §10.7): lowered
//! like `initial` but executed once AFTER the scheduler exits ($finish,
//! deadlock or no future events); timing controls inside a final are
//! rejected.  Supported
//! expressions: constants, casts
//! (`'(type)(expr)`), operations (arithmetic, bitwise, logical, reductions,
//! shifts, comparisons, mux, concat/replicate), refs, bit/part/indexed-part
//! selects, array-element selects (`mem[i]`, `a[i][j]`, `mem[i][3:0]`),
//! `$clog2`, `$bits`, `$signed`/`$unsigned`, `$time`, `$test$plusargs`,
//! `$value$plusargs`, and hierarchical
//! references (`top.u0.sig` — N-part paths whose final element resolves to a
//! signal) on both the READ and WRITE sides of an assignment; hierarchical
//! write targets may carry a trailing select (`top.u0.sig[3:0]`,
//! `top.u0.sig[2]`, `top.u0.sig[3 +: 4]`) with constant integer
//! indices/bounds only (the trailing select is recovered from the node name or
//! admitted source when the semantic snapshot omits its bounds). Process
//! status/equality queries remain pointer-identity operations, not packed
//! value conversions.
//!
//! The supported real subset covers procedural scalar variables, fixed unpacked
//! real and shortreal arrays, scalar real and shortreal ports, real and
//! shortreal parameters, mixed arithmetic and conditions, ordinary real
//! `case`, packed/real casts and assignment, continuous and NBA assignment,
//! real-returning value-formal subroutines, shortreal rounding, combinational
//! sensitivity, any-change event controls, `wait` conditions, and
//! `%f`/`%e`/`%g` display.
//! Packed-to-real conversion uses all model-sized limbs and treats X/Z bit
//! positions as zero; real-to-packed conversion rounds halves away from zero
//! and follows the generated model's packed capacity.
//!
//! Rejected with an `Err`: fork/join inside a function/task body, task calls
//! inside function bodies, recursive delay-bearing tasks, timing-bearing
//! class tasks, unresolved cross-instance function/task calls, string signals
//! and string parameters, class string/chandle/nested-class properties, unsupported
//! aggregate/container/reference-real subprogram contexts, widths at or above
//! the backend's exclusive generated-model capacity, and malformed
//! IR/value widths that exceed the runtime model capacity,
//! hierarchical WRITES whose final path element does not resolve to a
//! per-instance signal, hierarchical write targets with variable or
//! expression select indices/bounds, ordinary select LHS or
//! nonblocking assignment on a collapsed inout-net member (the group scan
//! rejects these before emission; clocking inout drives use their dedicated
//! resolved-net NBA path), unsupported aggregate/non-static declaration
//! initializer forms, unsupported resolved-net classes, aggregate pattern
//! display values, and unknown `$display`/`$monitor`/`$strobe` format
//! specifiers.  Structural primitives outside the supported builtin
//! set are rejected with explicit messages: switch/transistor primitives,
//! sequential UDP instances, charge-strength specifications, illegal
//! vector continuous strengths, and unsupported dynamic resolved-net targets.
//! Fixed-array elements and packed selected targets use the typed inertial
//! lowering path, as do supported whole, selected, and multi-output
//! `buf`/`not` gate forms. Expression, hierarchical, unequal-width, and
//! large-terminal gate forms remain explicit boundaries. Array constructs
//! rejected with a clear message include
//! dimension bounds that are not plain constants (an implicit `[N]` size —
//! declare `[0:N-1]` explicitly), array slices (partial indexing of a
//! multi-dimensional array), indexed part-selects on an array element, and
//! non-constant declaration-initializer elements. `$displayon`/
//! `$displayoff` are skipped with a warning. Waveform controls (`$dumpfile`/
//! `$dumpvars`/`$dumpon`/`$dumpoff`/`$dumpall`/`$dumpflush`/`$dumplimit`)
//! lower explicitly into the IR.
//! Interface instances are captured by the database walk, including inside
//! generate scopes. Slang resolves interface and modport member references
//! directly to storage on the connected concrete interface instance, so no
//! per-port storage copy or runtime link process is needed. Interface body
//! processes (always/initial/always_comb blocks inside an interface
//! definition) emit under that actual instance.
//!
//! # Database capture notes
//!
//! The database ([`crate::core::db::Db`]) does not capture every property the
//! frontend exposes. The lowering behavior for those cases is:
//!
//! - Array declaration initializers remain structural fills. Scalar variable
//!   declaration initializers arrive through `Db::vars_init` and lower to
//!   typed operations: SystemVerilog 2009 values apply before ordinary
//!   processes, while Verilog-2001 values execute in the active region.
//!   True-net forms (`wire`/`tri`/logic-net) are continuous drivers: constant
//!   RHSs run once and dynamic RHSs use a precomputed, deduplicated sensitivity
//!   set.
//! - Port connections through a bit/part select are linked on the base signal
//!   instead of being warned and skipped (the connection's select-ness is not
//!   captured; `high`/`low` resolve to the base net/var).
//! - Packed/real `force`/`release` statements are emitted through canonical
//!   target descriptors; selected net parts and packed concatenations retain
//!   their underlying drivers;
//!   procedural continuous assignment/deassignment lower to enable-guarded
//!   processes (see `lower_proc_cont_assign`).
//! - Explicit event expressions (including non-or/edge forms such as
//!   `@(a && b)`) retain dependencies from the expression and legal called
//!   function bodies, not from unrelated statements in the controlled body.
//!   Automatic locals and formals are copied into evaluator-owned frames.
//! - The signal declaration order in the emitted C is deterministic
//!   (collection order); the old codegen iterated a hash map, so its order
//!   varied between runs.
//!
//! # Backend limitations
//!
//! - X and Z are stored and displayed distinctly (`$display` prints 'x' vs
//!   'z'; `===`/`!==` compare them literally), and casez/casex wildcard
//!   matching is supported per LRM 12.5.1.  In every other expression context
//!   Z behaves as X (LRM 11.4.5), and identity/copy ops (mux with a known
//!   select, selects, resize, concat) carry Z through unchanged.
//! - Vectors use the generated model's packed capacity (strictly below the
//!   backend's exclusive `1 << 20` limit). Division/modulo/power preserve that
//!   model-sized limb width; backend and runtime checks reject malformed or
//!   over-capacity values defensively.
//! - Time scales are the frontend's per design element: `#N` delays scale by
//!   the calling module's time unit, and elements that declare none take the
//!   compilation's default (`--timescale`, else 1ns/1ps; the
//!   `missing-timescale` lint rule reports them), and `$time` returns the
//!   current time in the calling module's unit.  The scheduler runs in design-precision ticks
//!   (the finest precision across the design), so the runtime itself is
//!   timescale-agnostic. Procedural delay expressions first round to local
//!   module precision before conversion to design ticks.
//! - Unsized fill literals propagate through packed expression and case
//!   contexts; self-determined concatenation/replication operands stay one bit.
//! - Generate-block processes are supported: processes inside gen scopes are
//!   emitted exactly like instance processes, with genvar references inlined
//!   to the gen-scope parameter values.  Gen-scope continuous assignments and
//!   genvar parameter references are supported.
//! - Ordinary `always` is a repeated procedure even when its body contains no
//!   wait. `always_comb` and `always_latch` retain their separate time-zero and
//!   implicit-sensitivity shaping; a zero-time ordinary loop is bounded by the
//!   generated runtime budget instead of being silently run once.
//! - Intra-assignment delays capture the RHS immediately. Blocking writes
//!   suspend until the scaled delay expires; NBAs capture their destination
//!   and schedule a future NBA without suspending the issuing process.
//!   Selected NBAs merge only their selected bits at commit time.
//!   Continuous and gate drivers capture inertial updates independently of
//!   their evaluation processes. See `docs/sim_features.md` for supported
//!   timing forms and remaining boundaries. Program process identity is
//!   retained in the IR so program initial and continuous-assignment
//!   processes launch in Reactive and `$exit` remains a typed runtime
//!   operation.

use crate::IdMap;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};

use super::timescale::{real_delay_ticks, round_time_literal, time_literal_delay_ticks, Timescale};
use super::CodegenError;
use crate::core::db::{
    AggregateKind, AggregateLayout, AggregateMember, AlwaysKind, ArrayKind,
    AssignmentPatternKeyType, AssociativeIndex, CaseKind as DbCaseKind, ClockingEdge, ClockingSkew,
    ConstantSource, ConstantType, Db, Direction as DbDirection, DriverDelay, EventSpec,
    EventTriggerTiming, ExprKind, FoldedConstant, ImmediateAssertionKind, IntraControl,
    JoinKind as DbJoinKind, NetType, NodeId, NodeKind, Operation, PackedMember, PrimClass,
    PrimitiveType, ProcessKind, StmtKind, StreamingDirection as DbStreamingDirection, Strength,
    TypeDescriptor, TypeId, TypeShape, UnconnectedDrive, VariableLifetime,
};
use crate::core::elab::{self, Bit, Val};
use crate::core::model::TypeInfo;
use crate::core::value::ValueData;
use crate::ffi::slang::LanguageEdition;
use crate::sim::emit_c::{
    display_ident, event_global_name, function_ident, global_name, ident, path_ident,
    real_global_name, scoped_name, strip_lib, LLG_MAX_WIDTH,
};
use crate::sim::ir::{
    FrameId, IrAssocKey, IrAssocTraversal, IrBinOp, IrBitQuery, IrCall, IrCallArg, IrCallExpr,
    IrCapture, IrCapturedBranch, IrCaseItem, IrCaseKind, IrChandleExpr, IrClockingSampleMode,
    IrConst, IrContainer, IrContainerExpr, IrContainerKind, IrContainerStmt, IrDeferredAction,
    IrDelay, IrDependency, IrDepth, IrDisplayRadix, IrEdge, IrElemSel, IrEvent, IrEventCapture,
    IrEventContext, IrEventRef, IrExpr, IrExprKind, IrFormal, IrImmediateAssertionKind,
    IrInertialDelay, IrInitPhase, IrInitTarget, IrInitialization, IrJoinKind, IrLhs,
    IrMemoryAddressingPolicy, IrMemoryRadix, IrMemoryView, IrModel, IrNetAliasBinding, IrProcess,
    IrProcessKind, IrRealBinOp, IrRealUnOp, IrSeverityLevel, IrShape, IrSignal, IrStmt,
    IrStochasticStmt, IrStreamDirection, IrStreamTarget, IrSysFunc, IrTimeKind, IrTransitionDelay,
    IrType, IrUnOp, IrUniquePriorityCheck, IrWaitSrc, StorageKind, StorageLifetime,
    StorageOwnership, StorageRef, LLG_MAX_NET_DRIVERS,
};

fn sorted_node_ids<T>(map: &HashMap<NodeId, T>) -> Vec<NodeId> {
    let mut nodes = map.keys().copied().collect::<Vec<_>>();
    nodes.sort_by_key(|node| node.index());
    nodes
}

fn sorted_node_set(nodes: &HashSet<NodeId>) -> Vec<NodeId> {
    let mut nodes = nodes.iter().copied().collect::<Vec<_>>();
    nodes.sort_by_key(|node| node.index());
    nodes
}

mod assertion_context;
mod clocking_context;
mod delays;
mod evaluation_order;
mod initialization;
mod nesting;
mod net_delay_layout;
mod packed_geometry;
mod plain_groups;
mod references;
mod selections;
mod two_state_selects;

mod assertions;
mod checkers;
mod collection;
pub use collection::SdfCommand;
mod containers;
mod coverage;
mod expressions;
mod objects;
use collection::HoistedValue;
use objects::NativeNbaValue;
mod randomization;
mod statements;

/// The lowered computation of one builtin gate primitive
/// ([`NodeKind::Gate`]).
enum GateOp {
    /// `and`/`or`/`xor` (and the negated nand/nor/xnor): reduce the inputs
    /// left-to-right with the two-input op, then optionally negate.
    Reduce(IrBinOp, bool),
    /// `buf`: identity copy of the single input.
    Copy,
    /// `not`: bitwise negation of the single input.
    Not,
    /// `bufif0/1`, `notif0/1`: three-terminal enable gates — an ACTIVE
    /// enable passes the (optionally inverted) data through like `buf`/`not`
    /// (LRM 1364-1995 §7.4 Table 7-5), an INACTIVE one drives Z.  Lowered to
    /// `sv4_mux(en, data|data, Z)` / `sv4_mux(en, Z, ~(data|data))`: the
    /// mux is an identity/copy context that would carry a data Z verbatim,
    /// so the passing arm is z→x-normalized with `data|data` first.
    Enable { invert_out: bool, active_high: bool },
    /// `pullup`/`pulldown`: constant 1/0 driver over the terminal width.
    Pull(bool),
    /// A scalar combinational user-defined primitive truth table.
    Udp,
}

/// A real expression is represented by width zero; packed values are never
/// zero-width in the lowering.  This keeps lowered expressions compact while
/// making accidental vector operations easy to reject.
const REAL_EXPR_WIDTH: u32 = 0;

/// Maximum function/task call nesting in the generated C; the depth guard at
/// the top of every emitted function returns all-X beyond this.
const LLG_MAX_FUNC_DEPTH: u32 = 256;

/// Native pointer-valued SystemVerilog declarations. Class handles share the
/// existing object ABI with `chandle`; their nominal layout and method
/// receiver are carried separately by the class tables below.
pub(super) fn is_handle_kind(kind: &str) -> bool {
    matches!(kind, "chandle" | "class" | "virtual_interface")
}

/// The generated C model plus non-fatal warnings collected while lowering.
pub struct GeneratedModel {
    /// Complete `model.c` source: `#include "llg_rt.h"`, signal globals,
    /// process functions, and `main`.
    pub model_c: String,
    /// The C files of a large model: a shared header and several
    /// translation units cut from `model_c` (`sim::emit_c` units,
    /// `LLG_MODEL_UNIT_BYTES`). Empty when `model_c` is the one `model.c`.
    pub units: Vec<(String, String)>,
    /// Deterministic `model.symbols.tsv`: shortened C identifier, tab, original
    /// identifier, newline; sorted by shortened name and empty without renames.
    pub symbols_tsv: String,
    /// The design name (also embedded in the model's first comment line).
    pub design_name: String,
    /// Non-fatal diagnostics about supported lowering limitations, each
    /// with the source location of its construct when lowering had one.
    pub warnings: Vec<crate::sim::codegen::CodegenWarning>,
    /// SDF log files (`$sdf_annotate` log_file argument) and their
    /// contents, for the driver to write.
    pub sdf_logs: Vec<(String, String)>,
}

impl GeneratedModel {
    /// Generated files for the CMake builder or a standalone source export:
    /// the model's C files and the symbol map, a debugging sidecar that is
    /// never compiled.
    pub fn sources(&self) -> Vec<(&str, &str)> {
        let symbols = ("model.symbols.tsv", self.symbols_tsv.as_str());
        if self.units.is_empty() {
            return vec![("model.c", self.model_c.as_str()), symbols];
        }
        self.units
            .iter()
            .map(|(name, text)| (name.as_str(), text.as_str()))
            .chain(std::iter::once(symbols))
            .collect()
    }
}

/// Waveform dumping requested by the driver (`llg --wave`), independent of
/// `$dumpfile`/`$dumpvars` in the design.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WaveformOptions {
    /// Output file; its `.vcd` or `.fst` extension selects the format. A
    /// relative path resolves like a `$dumpfile` name, from the simulator's
    /// working directory (under `LLG_SIM_OUT_DIR` when set), and
    /// `LLG_SIM_WAVE_FILE` still replaces it at run time.
    pub file: String,
    /// Hierarchy levels dumped below each top instance; 0 dumps every level.
    pub depth: u32,
}

/// End-to-end simulator generation options.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodegenOptions {
    /// Optimization passes applied before C emission.
    pub optimization: crate::sim::opt::OptConfig,
    /// Stackless-coroutine analysis tunables.
    pub execution: crate::sim::execution::ExecutionAnalysisOptions,
    /// Compile-time value descriptor and compact kernel selection.
    pub value_config: crate::sim::value_backend::ValueConfig,
    /// Dump waveforms from time zero without design system tasks. The
    /// design's `$dump*` tasks then run too (its `$dumpvars` selections are
    /// ignored, its controls apply).
    pub waveform: Option<WaveformOptions>,
    /// Run the design's `$dumpfile`, `$dumpvars`, `$dumpon`, `$dumpoff`,
    /// `$dumpall`, `$dumpflush` and `$dumplimit` (`--wave-tasks`). Off by
    /// default (decision S47-D16): without it or `waveform` the tasks do
    /// nothing, the model is built without waveform support, and the first
    /// task a run executes prints one SIM-024 note.
    pub wave_tasks: bool,
    /// Record every change of a dumped variable, in execution order, instead
    /// of its end-of-step value (`--wave-deltas`, decision S47-D15). Applies
    /// to `$dumpvars` dumps too; a model without dumping ignores it.
    pub wave_deltas: bool,
    /// Emit the VPI object catalog even when the design calls no user system
    /// task or function. A VPI application loaded at run time
    /// (`LLG_VPI_PLUGIN`) or linked with `--dpi-lib` reaches design objects
    /// only through this catalog; without it the model carries no catalog
    /// data and keeps no storage alive for VPI visibility.
    pub vpi: bool,
    /// Global module path pulse controls (`--pulse-reject`, `--pulse-error`,
    /// `--pulse-style`, `--show-cancelled`; IEEE 1800-2009 30.7.2, 30.7.4).
    pub path_pulse: crate::sim::ir::IrPathPulseOptions,
    /// Global timing check controls (`--no-timing-checks`, `--no-notifiers`,
    /// `--no-timing-check-messages`; IEEE 1800-2009 31).
    pub timing_checks: crate::sim::ir::IrTimingCheckOptions,
    /// SDF files annotated before simulation starts (`--sdf`), in order.
    pub sdf: Vec<SdfCommand>,
    /// Names (with `$`) of the user system functions declared for VPI
    /// applications (`--define-system-task` function prototypes; see
    /// [`user_system_function_name`]). Evaluated event controls, waits and
    /// force sources that call one are evaluated by the waiting process,
    /// because a calltf may write any object through VPI.
    pub user_system_functions: Vec<String>,
    /// Keep every input and output port of a model with the VPI catalog a
    /// continuous assignment between nets of their own (`--vpi-port-delays`),
    /// so a VPI application can give any port module input port delays or
    /// intermodule path delays (IEEE 1800-2009 37.14, 38.32). Without it
    /// such a model merges net ports as one without VPI does (decisions
    /// A21-D2, A21-D4, A21-D5), and a port whose two sides are one
    /// simulated net takes no delays.
    pub vpi_port_delays: bool,
    /// Code coverage kinds collected from time 0 without a `$coverage_*`
    /// call (`--code-coverage`, `simulator.code_coverage`): each requested
    /// kind is compiled in and started as a `$coverage_control` START at
    /// time 0 would start it (IEEE 1800-2009 40.3.2.1).
    pub code_coverage: CodeCoverageKinds,
}

/// The statement and toggle coverage kinds an invocation requests
/// (`--code-coverage[=statement,toggle]`, `simulator.code_coverage`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CodeCoverageKinds {
    pub statement: bool,
    pub toggle: bool,
}

impl CodeCoverageKinds {
    /// Both kinds: `--code-coverage` without a list.
    pub const ALL: Self = Self {
        statement: true,
        toggle: true,
    };

    /// Parse the kind names of `--code-coverage=<list>` or the entries of
    /// `simulator.code_coverage`: `statement` and `toggle`, each at most
    /// once in effect; no name, an empty name or another name is an error.
    pub fn parse<'a>(names: impl IntoIterator<Item = &'a str>) -> Result<Self, String> {
        let mut kinds = Self::default();
        let mut any = false;
        for name in names {
            match name {
                "statement" => kinds.statement = true,
                "toggle" => kinds.toggle = true,
                other => {
                    return Err(format!(
                        "unknown code coverage kind `{other}` (expected statement or toggle)"
                    ))
                }
            }
            any = true;
        }
        if any {
            Ok(kinds)
        } else {
            Err("expected statement, toggle or both".to_owned())
        }
    }
}

/// The name of the system function a `--define-system-task` prototype
/// declares (`function int $f(...)` gives `$f`); `None` for a task
/// prototype or a prototype without a `$` name.
pub fn user_system_function_name(prototype: &str) -> Option<&str> {
    let rest = prototype.trim_start().strip_prefix("function")?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let start = rest.find('$')?;
    let name = &rest[start..];
    let end = name[1..]
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$'))
        .map_or(name.len(), |end| end + 1);
    (end > 1).then(|| &name[..end])
}

/// Lower an owned Slang semantic database with default optimizations.
pub fn generate(db: &Db) -> Result<GeneratedModel, CodegenError> {
    generate_with_opts(db, &crate::sim::opt::OptConfig::default())
}

/// Lower an owned Slang semantic database with explicit optimizations.
pub fn generate_with_opts(
    db: &Db,
    cfg: &crate::sim::opt::OptConfig,
) -> Result<GeneratedModel, CodegenError> {
    generate_from_db_with_opts(db, cfg)
}

/// Lower an owned database with explicit optimization and execution-analysis
/// options. The stackless analysis is not consumed by C emission in Phase 2.
pub fn generate_with_codegen_options(
    db: &Db,
    options: &CodegenOptions,
) -> Result<GeneratedModel, CodegenError> {
    generate_from_db_with_codegen_options(db, options)
}

/// Lower an already-owned database with an explicit optimization
/// configuration.
///
/// Reuse this entry point when producing multiple variants of one elaborated
/// design. The executable lowering remains independent of the frontend
/// snapshot lifetime because the database owns its semantic relationships.
pub fn generate_from_db_with_opts(
    db: &Db,
    cfg: &crate::sim::opt::OptConfig,
) -> Result<GeneratedModel, CodegenError> {
    generate_from_db_with_codegen_options(
        db,
        &CodegenOptions {
            optimization: *cfg,
            ..CodegenOptions::default()
        },
    )
}

/// Lower an already-owned database with all generation tunables.
pub fn generate_from_db_with_codegen_options(
    db: &Db,
    options: &CodegenOptions,
) -> Result<GeneratedModel, CodegenError> {
    generate_from_db_with_codegen_options_impl(db, options).map_err(CodegenError::new)
}

/// Consume the database, releasing its semantic arenas before execution lowering
/// and C rendering. Borrowing generation APIs remain available for model reuse.
pub fn generate_from_owned_db_with_opts(
    db: Db,
    cfg: &crate::sim::opt::OptConfig,
) -> Result<GeneratedModel, CodegenError> {
    let options = CodegenOptions {
        optimization: *cfg,
        ..CodegenOptions::default()
    };
    generate_from_owned_db_with_codegen_options(db, &options)
}

/// Consume the database with all generation tunables, releasing its arenas
/// before execution lowering and C rendering.
pub fn generate_from_owned_db_with_codegen_options(
    db: Db,
    options: &CodegenOptions,
) -> Result<GeneratedModel, CodegenError> {
    let lowered = lower_model(&db, options).map_err(CodegenError::new)?;
    drop(db);
    finish_generation(lowered, options).map_err(CodegenError::new)
}

fn generate_from_db_with_codegen_options_impl(
    db: &Db,
    options: &CodegenOptions,
) -> Result<GeneratedModel, String> {
    finish_generation(lower_model(db, options)?, options)
}

struct LoweredModel {
    model: IrModel,
    design_name: String,
    /// CODEGEN-010 warnings, framed like errors (`error::located`) when
    /// they have a location; `GeneratedModel` splits the frame out.
    warnings: Vec<String>,
    sdf_logs: Vec<(String, String)>,
    /// The design calls a `$coverage_*` function (40.3.2).
    coverage_api_used: bool,
    /// Storage that `$monitor` reports mark at each write.
    monitor_reads: statements::nba_merge::MonitorReads,
    /// Some port sink shares variable storage (decisions A21-D1..D3), which
    /// a model that keeps the VPI catalog does not allow.
    shared_variable_ports: bool,
    /// Collapsed net ports whose sink a time-zero observer reads but whose
    /// root net does not start at X on every bit: lowered again with these
    /// ports kept as links (`collection/port_aliases.rs`).
    retry_ports: Vec<NodeId>,
    /// Converting net ports whose sink a strength reader names: lowered
    /// again with their bits joined (`collection/nets/port_merges.rs`,
    /// decision T1-D13).
    strength_link_ports: Vec<NodeId>,
    /// Some net is plain storage or some net group is plain
    /// (`plain_groups.rs`), which a model that keeps the VPI catalog does
    /// not allow.
    plain_nets: bool,
    /// Plain nets that this lowering showed must keep their group: lowered
    /// again with them resolved (`collection/nets/plain_nets.rs`).
    plain_net_retries: Vec<NodeId>,
}

/// The semantic model of a design that passed the simulation checks.
fn checked_semantic(db: &Db) -> Result<crate::sim::semantic::SemanticModel<'_>, String> {
    let semantic_stage = crate::profile::Stage::new("semantic");
    let semantic = crate::sim::semantic::SemanticModel::from_db(db);
    // Constructs rejected by design report first and together, ahead of the
    // first generic coverage issue that one of them may also cause.
    let legacy = crate::sim::legacy_unsupported::scan(&semantic);
    if !legacy.is_empty() {
        return Err(legacy.join("\n"));
    }
    if let Err(issues) = semantic.validate_simulation() {
        if let Some(issue) = issues.into_iter().next() {
            return Err(match issue.located(&semantic) {
                (text, Some(location)) => super::error::located(&location, text),
                (text, None) => text,
            });
        }
        return Err("simulation validation failed without an issue".to_owned());
    }
    drop(semantic_stage);
    Ok(semantic)
}

/// The design's top instances after the program checks.
fn collect_tops(cg: &mut Codegen<'_>) -> Result<Vec<NodeId>, String> {
    cg.validate_program_constructs()?;
    if cg.db.has_checker_instances() {
        cg.validate_checker_constructs()?;
    }
    let tops = cg.collect_design()?;
    if tops.is_empty() {
        return Err("no top modules in the elaborated design".to_string());
    }
    Ok(tops)
}

/// Net groups, module paths and timing checks: everything SDF annotation
/// targets, lowered before any process.
fn lower_timing_metadata(
    cg: &mut Codegen<'_>,
    tops: &[NodeId],
    options: &CodegenOptions,
) -> Result<(), String> {
    // Collapse inout-port net groups (parent + child nets → one resolved
    // simulated net) before any signal/process lowering so member reads and
    // writes use the resolution cell.
    cg.bind_reference_ports()?;
    // Timescales must be fixed before any `#delay`/`$time` is lowered so the
    // design precision (scheduler tick unit) is consistent across the model.
    cg.collect_timescales();
    cg.model.path_pulse = options.path_pulse;
    cg.model.timing_check_options = options.timing_checks;
    // SDF files are read against the design before the targets are
    // lowered, which give annotated gates writable delays and annotated
    // combined checks runtime resettlement.
    let sdf_read_stage = crate::profile::Stage::new("lowering.sdf_read");
    cg.read_sdf_annotations(tops, &options.sdf)?;
    if options.vpi {
        cg.reserve_vpi_delays();
    }
    drop(sdf_read_stage);
    // Net port sinks collapse while the groups are built; variable ports
    // after the timing metadata (`collection/port_aliases.rs`).
    cg.build_net_groups()?;
    // Module paths name net groups and their structural driver sites.
    cg.lower_module_paths()?;
    // SDF interconnect delays add a path stage to their load port nets.
    cg.lower_sdf_loads()?;
    // Timing checks read the same terminals and the instance's variables.
    cg.lower_timing_checks()?;
    let _sdf_map_stage = crate::profile::Stage::new("lowering.sdf_map");
    cg.map_sdf_annotations(tops)
}

/// The SDF annotation targets of a design: its instance tree, ports, and
/// the specify paths and timing checks the model built with `options` has,
/// with their model rows. Only the lowering steps that produce timing
/// metadata run; no model is generated.
pub fn sdf_targets(
    db: &Db,
    options: &CodegenOptions,
) -> Result<crate::sim::sdf::SdfTargets, CodegenError> {
    let result = (|| -> Result<crate::sim::sdf::SdfTargets, String> {
        let semantic = checked_semantic(db)?;
        let mut cg = Codegen::new(&semantic);
        let tops = collect_tops(&mut cg)?;
        lower_timing_metadata(&mut cg, &tops, options)?;
        Ok(cg.build_sdf_targets(&tops))
    })();
    result.map_err(CodegenError::new)
}

fn lower_model(db: &Db, options: &CodegenOptions) -> Result<LoweredModel, String> {
    lower_model_with_ports(db, options, &collection::record_column_choice(db))
}

/// Lower with the port sharing the model needs.
fn lower_model_with_ports(
    db: &Db,
    options: &CodegenOptions,
    columns: &HashSet<TypeId>,
) -> Result<LoweredModel, String> {
    // A VPI application may write either side of a port, so a model that
    // keeps the VPI catalog keeps every port whose sink would share a
    // variable's storage as a link (a put on the sink must not reach the
    // variable); net ports merge as without VPI (both names are one
    // simulated net, as a put or force through either name shows), unless
    // the application needs port delays (`--vpi-port-delays`). User system
    // calls are known only once the bodies are lowered: a design that has
    // them is lowered again as a VPI model.
    let vpi_sharing = if options.vpi_port_delays {
        PortSharing::Separate
    } else {
        PortSharing::Nets
    };
    let first = if options.vpi {
        vpi_sharing
    } else {
        PortSharing::All
    };
    let lowered = lower_model_retrying(db, options, first, columns)?;
    if first == PortSharing::All
        && !lowered.model.vpi_compile_calls.is_empty()
        && (lowered.shared_variable_ports
            || lowered.plain_nets
            || vpi_sharing == PortSharing::Separate)
    {
        drop(lowered);
        return lower_model_retrying(db, options, vpi_sharing, columns);
    }
    Ok(lowered)
}

/// Lower with port sharing `sharing`. A collapsed net port whose time-zero
/// start the lowered model shows to differ from the link's is kept as a
/// link in a further lowering; keeping a link only makes its sink a driven
/// net that starts at X, so a second retry does not occur in practice, and
/// storage sharing is switched off after it as a bound. A plain net that
/// the lowering shows must stay resolved is resolved in the further
/// lowering; resolving a net gives no other net a reason to be resolved.
fn lower_model_retrying(
    db: &Db,
    options: &CodegenOptions,
    sharing: PortSharing,
    record_columns: &HashSet<TypeId>,
) -> Result<LoweredModel, String> {
    let mut excluded = HashSet::new();
    let mut strength = HashSet::new();
    let mut resolved = HashSet::new();
    for _ in 0..MAX_PORT_COLLAPSE_RETRIES {
        let lowered = lower_model_with(
            db,
            options,
            sharing,
            &PortPlan {
                excluded: &excluded,
                strength: &strength,
                resolved: &resolved,
            },
            record_columns,
        )?;
        if lowered.retry_ports.is_empty()
            && lowered.strength_link_ports.is_empty()
            && lowered.plain_net_retries.is_empty()
        {
            return Ok(lowered);
        }
        excluded.extend(lowered.retry_ports.iter().copied());
        strength.extend(lowered.strength_link_ports.iter().copied());
        resolved.extend(lowered.plain_net_retries.iter().copied());
    }
    // The bound shares no variable storage, so no net is plain storage.
    let bound = if sharing == PortSharing::Separate {
        PortSharing::Separate
    } else {
        PortSharing::Merges
    };
    lower_model_with(
        db,
        options,
        bound,
        &PortPlan {
            excluded: &HashSet::new(),
            strength: &strength,
            resolved: &HashSet::new(),
        },
        record_columns,
    )
}

/// The ports and nets a lowering treats apart from the sharing rule:
/// collapsed sinks kept as links, converting ports joined for a strength
/// reader, and single-driver nets kept resolved instead of plain storage.
struct PortPlan<'a> {
    excluded: &'a HashSet<NodeId>,
    strength: &'a HashSet<NodeId>,
    resolved: &'a HashSet<NodeId>,
}

/// Which ports a lowering lets share storage or merge their nets.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PortSharing {
    /// Every storage alias (A21-D1..D3) and net merge (A21-D4, A21-D5).
    All,
    /// Net sinks of net sources alias (A21-D2) and nets merge; variables
    /// keep their links (models with the VPI catalog).
    Nets,
    /// Nets merge; every storage alias is off.
    Merges,
    /// Every input and output port keeps its link (`--vpi-port-delays`).
    Separate,
}

/// Lowerings that may keep further net ports as links or nets resolved
/// before every port keeps its link and every net is resolved
/// ([`lower_model`]).
const MAX_PORT_COLLAPSE_RETRIES: usize = 3;

fn lower_model_with(
    db: &Db,
    options: &CodegenOptions,
    sharing: PortSharing,
    ports: &PortPlan<'_>,
    record_columns: &HashSet<TypeId>,
) -> Result<LoweredModel, String> {
    let waveform = options.waveform.as_ref();
    let dump_tasks = options.wave_tasks || waveform.is_some();
    // Without any dump the per-delta mode has nothing to record and must not
    // cost the model its plain nets or merged updates.
    let wave_deltas = options.wave_deltas && dump_tasks;
    let semantic = checked_semantic(db)?;
    let lowering_stage = crate::profile::Stage::new("lowering");
    let mut cg = Codegen::new(&semantic);
    cg.dump_tasks = dump_tasks;
    // A dumped static function shows its result like any other variable.
    cg.vpi_return_signals =
        options.vpi || waveform.is_some() || (dump_tasks && db_dumps_waveforms(db));
    cg.user_system_functions = options.user_system_functions.iter().cloned().collect();
    cg.collapse_ports = sharing == PortSharing::All;
    cg.alias_net_ports = matches!(sharing, PortSharing::All | PortSharing::Nets);
    cg.merge_ports = sharing != PortSharing::Separate;
    cg.port_collapse_exclusions = ports.excluded.clone();
    cg.strength_links.requested = ports.strength.clone();
    // A net is plain storage only where nothing can tell it from its
    // driver: no VPI catalog (its sharing keeps variable ports apart) and
    // no per-delta waveform (`collection/nets/plain_nets.rs`).
    cg.plain_nets.enabled = sharing == PortSharing::All && !wave_deltas;
    cg.plain_nets.excluded = ports.resolved.clone();
    cg.record_column_types = record_columns.clone();
    cg.check_fsm_pragmas()?;
    let tops = collect_tops(&mut cg)?;
    cg.plan_code_coverage(options.vpi, options.code_coverage);
    if !cg.checker_free.is_empty() {
        cg.plan_free_variables()?;
    }
    if let Some(waveform) = waveform {
        // A depth applies below each top instance, like `$dumpvars(depth, top)`;
        // depth 0 with no scopes selects the complete design.
        let scopes = if waveform.depth == 0 {
            Vec::new()
        } else {
            tops.iter().map(|top| cg.waveform_name_for(*top)).collect()
        };
        cg.model.waveform = true;
        cg.model.wave_start = Some(crate::sim::ir::IrWaveStart::new(
            waveform.file.clone(),
            crate::sim::ir::IrWaveDumpVars::new(waveform.depth, scopes),
        ));
    }
    cg.model.wave_deltas = wave_deltas;
    let compilation_units = cg.compilation_unit_scopes();
    lower_timing_metadata(&mut cg, &tops, options)?;
    cg.collapse_variable_ports()?;
    cg.collect_clocking_storage()?;
    cg.validate_const_method_writes()?;
    cg.validate_process_semantics()?;
    // Functions/tasks become static C functions (prototypes first so bodies
    // may call each other regardless of declaration order), lowered before any
    // process code references them.
    cg.emit_class_func_prototypes()?;
    for top in &tops {
        cg.emit_func_prototypes(*top)?;
    }
    for package in db.packages() {
        cg.emit_func_prototypes(*package)?;
    }
    for unit in &compilation_units {
        cg.emit_func_prototypes(*unit)?;
    }
    // Virtual-interface descriptors need both concrete member storage and
    // subroutine prototypes. Build them before any body is lowered so all
    // call sites share one rebinding table.
    cg.collect_virtual_interfaces()?;
    // Covergroup sample bodies and sampling events, before any body that
    // constructs or samples an instance.
    cg.emit_covergroups()?;
    cg.prepare_static_effect_sites();
    cg.emit_class_func_bodies()?;
    for top in &tops {
        cg.emit_func_bodies(*top)?;
    }
    for package in db.packages() {
        cg.emit_func_bodies(*package)?;
    }
    for unit in &compilation_units {
        cg.emit_func_bodies(*unit)?;
    }
    // Function bodies register hidden storage for static subprogram locals.
    // Re-run driver ownership checks with those declarations visible before
    // any process is lowered, so hierarchical continuous writes participate
    // in the same single-writer checks as module variables.
    cg.validate_process_semantics()?;
    // Three passes over the instance tree so every comb process, then every
    // link, then every always/initial process runs at t=0 in that order;
    // push order equals spawn order.
    // Runtime-valued net delays are set before any driver first runs.
    cg.emit_runtime_net_delay_updaters()?;
    for top in &tops {
        cg.emit_pass(*top, Pass::Comb)?;
    }
    for top in &tops {
        cg.emit_pass(*top, Pass::Links)?;
    }
    cg.note_strength_nets();
    for top in &tops {
        cg.emit_pass(*top, Pass::Procs)?;
    }
    cg.emit_clocking_processes()?;
    cg.check_coverage_block_events()?;
    cg.rank_class_keys();
    // Every process call site that requests a task specialization has been
    // lowered; their bodies may register initializers flushed below, and an
    // initializer may call a subroutine bound to a record (SIM-008), so drain
    // both until no specialization is pending.
    loop {
        cg.emit_task_specializations()?;
        cg.emit_array_initializers()?;
        cg.emit_record_statement_initializers()?;
        cg.emit_block_native_initializers()?;
        cg.emit_event_initializers()?;
        cg.emit_container_initializers()?;
        cg.emit_class_object_initializers()?;
        cg.emit_semaphore_initializers()?;
        cg.emit_string_object_initializers()?;
        cg.emit_native_record_initializers()?;
        cg.emit_mailbox_object_initializers()?;
        if cg.pending_specializations.is_empty() {
            break;
        }
    }
    if !cg.checker_free.is_empty() {
        cg.emit_free_variable_sets()?;
    }
    cg.collect_redrives(keeps_vpi_catalog(options, &cg.model))?;
    cg.finish_switch_network()?;
    // Sampled-value event clocks may be requested by any body lowered above.
    let sampled_clock_processes = cg.emit_sampled_clock_processes();
    let mut model = std::mem::replace(
        &mut cg.model,
        IrModel::new(String::new(), cg.default_timescale.precision_fs)
            .expect("the default timescale has non-zero precision"),
    );
    assertions::mark_sampled_cell_arrays(&mut model, &cg.sampled_cell_arrays, &cg.sampled_callees);
    let first_declaration_init = model.processes.len();
    cg.build_init_steps(&mut model)?;
    // Every driver site and delayed-driver start now exists.
    net_delay_layout::assign_net_delay_layouts(&mut model);
    plain_groups::mark_plain_groups(&mut model, cg.plain_nets.enabled && !cg.reads_sdf());
    let retry_ports = cg.port_collapse_retries(&model);
    let strength_link_ports = cg.strength_link_retries();
    let plain_net_retries = cg.plain_net_retries();
    if model.waveform {
        cg.collect_wave_variables(&mut model);
    }
    check_wave_variable_targets(&cg.wave_variable_targets, &model)?;
    // The timing rows serve only the catalog.
    let timing = if keeps_vpi_catalog(options, &model) {
        cg.vpi_timing_metadata(&tops)
    } else {
        Default::default()
    };
    model.vpi_delays_writable = options.vpi;
    model.vpi_delay_select = match db.delay_selection() {
        crate::ffi::slang::DelaySelection::Min => 0,
        crate::ffi::slang::DelaySelection::Typical => 1,
        crate::ffi::slang::DelaySelection::Max => 2,
    };
    // The assertion items exist before the catalog, which links each to
    // its expression objects.
    cg.populate_assertion_coverage(&mut model);
    cg.populate_fsm_coverage(&mut model)?;
    cg.populate_code_coverage(&mut model);
    cg.populate_vpi_metadata(&mut model, &tops, timing, options.vpi)?;
    cg.link_toggle_objects(&mut model);
    cg.populate_vpi_builtin_calls(&mut model);
    cg.finish_dpi(&mut model)?;
    if cg.class_event_ref_bound && cg.class_event_identity_read {
        for formal in model.funcs.iter_mut().flat_map(|func| &mut func.formals) {
            formal.event_marker = formal.event && formal.is_ref() && !formal.const_ref;
        }
    }
    // Final-block processes render like any other but spawn into the
    // post-simulation phase: they run after `llg_rt_run` returns, not at
    // t=0.
    let final_procs = std::mem::take(&mut cg.final_procs);
    let final_names = cg.order_final_procedures(&tops, final_procs)?;
    let assertion_action_procs = std::mem::take(&mut cg.assertion_action_procs);
    // SV 9.2.2.2.1: always_comb/always_latch evaluate once at time zero
    // after every initial and always procedure has started, so a reader
    // already waiting on their outputs observes that first result.
    let deferred = |process: &&crate::sim::ir::IrProcess| {
        matches!(
            process.kind,
            crate::sim::ir::IrProcessKind::Comb | crate::sim::ir::IrProcessKind::Latch
        )
    };
    // Sampled-clock tick processes start first so their event controls are
    // armed before any time-zero process can produce a clock event. Next
    // come the `always @(e) s` procedures, then the Verilog declaration
    // initializers (processes appended by `build_init_steps`), then every
    // other process in emission order: an `always` whose statement is an
    // event control is already waiting when continuous assignments, port
    // connections, Verilog initializers and `initial` procedures make their
    // time-zero changes (decision T0-D2; the start order of procedures is
    // left open by 4.7 and 9.2).
    let sampled_clock_set = sampled_clock_processes
        .iter()
        .map(String::as_str)
        .collect::<HashSet<_>>();
    let armed = |process: &&crate::sim::ir::IrProcess| process.armed();
    let (before_init, declaration_inits) = model.processes.split_at(first_declaration_init);
    model.spawns = startup_spawns(
        sampled_clock_processes.iter().map(String::as_str).chain(
            before_init
                .iter()
                .filter(armed)
                .chain(declaration_inits)
                .chain(
                    before_init
                        .iter()
                        .filter(|process| !deferred(process) && !armed(process)),
                )
                .chain(model.processes.iter().filter(deferred))
                .map(|process| process.c_name.as_str())
                .filter(|name| !sampled_clock_set.contains(name)),
        ),
        &final_names,
        &assertion_action_procs,
    );
    model.final_spawns = final_names;
    // Every read walk has run: the records they named get their markers.
    cg.mark_observed_records(&mut model);
    cg.mark_ref_rooted_records(&mut model);
    model.validate().map_err(|error| error.to_string())?;
    let design_name = std::mem::take(&mut cg.design_name);
    let warnings = std::mem::take(&mut cg.warnings);
    let sdf_logs = std::mem::take(&mut cg.sdf_logs);
    let coverage_api_used = cg.coverage_api_used;
    let monitor_reads = std::mem::take(&mut cg.monitor_reads);
    let shared_variable_ports = cg.shared_variable_ports;
    // A plain group drops its driver slots, which the VPI catalog keeps.
    let plain_nets = cg.plain_nets.any() || model.net_groups.iter().any(|group| group.plain);
    drop(cg);
    drop(semantic);
    drop(lowering_stage);
    Ok(LoweredModel {
        model,
        design_name,
        warnings,
        sdf_logs,
        coverage_api_used,
        monitor_reads,
        shared_variable_ports,
        retry_ports,
        strength_link_ports,
        plain_nets,
        plain_net_retries,
    })
}

/// One `$dumpvars` argument that names a variable, net or array element.
struct WaveVariableTarget {
    /// Waveform name, as the storage catalog spells it.
    name: String,
    /// Dotted source path, for the diagnostic.
    text: String,
    /// Calling scope.
    scope: String,
    /// `file:line:col` of the argument.
    location: String,
}

/// A `$dumpvars` variable argument must name waveform storage: a packed or
/// real signal, a static block or subroutine variable, an event, a record or
/// union whose members are such signals, or a fixed array or one of its
/// elements. Strings, class handles, dynamic, queue and associative arrays
/// and activation storage have no registration; naming one is an error
/// rather than a silently empty selection (S47-D9).
fn check_wave_variable_targets(
    targets: &[WaveVariableTarget],
    model: &IrModel,
) -> Result<(), String> {
    let under = |candidate: &str, name: &str| {
        candidate
            .strip_prefix(name)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['\u{1f}', '[']))
    };
    for WaveVariableTarget {
        name,
        text,
        scope,
        location,
    } in targets
    {
        let signal = model
            .signals
            .iter()
            .filter_map(|signal| signal.hdl_name.as_deref())
            .chain(model.wave_variables.iter().map(|variable| variable.name()))
            .any(|candidate| under(candidate, name));
        let array = model.arrays.iter().any(|array| {
            !array.activation
                && !array.hdl_name.is_empty()
                && (under(&array.hdl_name, name) || under(name, &array.hdl_name))
        });
        if !signal && !array {
            return Err(super::error::located(
                location,
                format!(
                    "`$dumpvars` argument `{text}` in `{scope}` has no VCD/FST representation: \
                     llg dumps packed and real variables and nets, their fixed unpacked \
                     arrays and unpacked structure members, single events, and the static \
                     packed, real and unpacked structure variables of blocks and \
                     non-automatic subroutines; strings, class handles, automatic \
                     variables, event arrays, block-level unpacked arrays and dynamic, \
                     queue and associative arrays are not dumped"
                ),
            ));
        }
    }
    Ok(())
}

/// Whether any `$dumpvars` runs in the design. Lowering needs the answer
/// before the statement is lowered, to give static results their storage.
fn db_dumps_waveforms(db: &Db) -> bool {
    db.node_ids().any(
        |id| matches!(&db.node(id).kind, NodeKind::SysCall { name, .. } if name == "$dumpvars"),
    )
}

/// Whether a VPI application can reach the model, which then keeps its
/// object catalog: generated for one (`CodegenOptions::vpi`) or calling a
/// user system task or function.
fn keeps_vpi_catalog(options: &CodegenOptions, model: &IrModel) -> bool {
    options.vpi || !model.vpi_compile_calls.is_empty()
}

fn finish_generation(
    lowered: LoweredModel,
    options: &CodegenOptions,
) -> Result<GeneratedModel, String> {
    let LoweredModel {
        mut model,
        design_name,
        warnings,
        sdf_logs,
        coverage_api_used,
        monitor_reads,
        ..
    } = lowered;
    if !keeps_vpi_catalog(options, &model) {
        model.vpi_objects.clear();
        model.vpi_typespecs.clear();
        model.vpi_dynamic = Default::default();
        model.vpi_code.clear();
        model.vpi_code_files.clear();
        model.vpi_udps.clear();
        model.vpi_call_rows.clear();
        for function in &mut model.funcs {
            function.vpi_automatics = Vec::new();
        }
        model.vpi_catalog = false;
        if let Some(coverage) = model.assertion_coverage.as_mut() {
            coverage
                .statements
                .iter_mut()
                .for_each(|item| item.code = None);
            coverage
                .toggles
                .iter_mut()
                .for_each(|toggle| toggle.object = None);
        }
    }
    // Assertion coverage tables serve only `$coverage_*` calls and VPI
    // applications; any other model is generated without them.
    if !model.vpi_catalog && !coverage_api_used {
        model.assertion_coverage = None;
    }
    // After the coverage tables are settled: their toggle and FSM watches
    // see each write.
    statements::nba_merge::merge_overridden_nbas(&mut model, &monitor_reads);
    // On the same settled coverage tables as the merge.
    statements::nba_shadows::assign_nba_shadows(&mut model, &monitor_reads);
    let execution_stage = crate::profile::Stage::new("execution");
    let mut execution =
        crate::sim::execution::ExecutionModel::lower_with_options(model, options.execution)
            .map_err(|error| error.to_string())?;
    drop(execution_stage);
    let optimization_stage = crate::profile::Stage::new("optimization");
    crate::sim::opt::run(&mut execution, &options.optimization)
        .map_err(|error| error.to_string())?;
    execution.validate().map_err(|error| error.to_string())?;
    drop(optimization_stage);
    let render_stage = crate::profile::Stage::new("render");
    let rendered = crate::sim::emit_c::render_with_value_config(execution, options.value_config)?;
    let units_stage = crate::profile::Stage::new("render.units");
    let units =
        crate::sim::emit_c::split_units(&rendered.source, crate::sim::emit_c::unit_bytes()?)?
            .unwrap_or_default();
    drop(units_stage);
    drop(render_stage);
    Ok(GeneratedModel {
        design_name,
        model_c: rendered.source,
        units,
        symbols_tsv: rendered.symbols_tsv,
        warnings: warnings
            .into_iter()
            .map(crate::sim::codegen::CodegenWarning::new)
            .collect(),
        sdf_logs,
    })
}

#[cfg(test)]
thread_local! {
    static SPAWN_FILTER_WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn startup_spawns<'a>(
    names: impl Iterator<Item = &'a str>,
    finals: &[String],
    assertion_actions: &HashSet<String>,
) -> Vec<String> {
    let finals = finals
        .iter()
        .map(|name| {
            #[cfg(test)]
            SPAWN_FILTER_WORK.with(|work| work.set(work.get() + 1));
            name.as_str()
        })
        .collect::<HashSet<_>>();
    names
        .filter(|name| {
            #[cfg(test)]
            SPAWN_FILTER_WORK.with(|work| work.set(work.get() + 2));
            !finals.contains(name) && !assertion_actions.contains(*name)
        })
        .map(str::to_owned)
        .collect()
}

impl<'a> Codegen<'a> {
    /// Record a node's lowered signal and keep the reverse index in step.
    fn insert_sig_global(&mut self, node: NodeId, info: SignalInfo) {
        let ir = info.ir;
        if let Some(old) = self.sig_globals.insert(node, info) {
            if old.ir != ir {
                self.unindex_sig_global(old.ir, node);
            }
        }
        self.sig_global_by_ir
            .entry(ir)
            .or_default()
            .insert(node.index(), node);
    }

    fn unindex_sig_global(&mut self, ir: usize, node: NodeId) {
        if let Some(nodes) = self.sig_global_by_ir.get_mut(&ir) {
            nodes.remove(&node.index());
            if nodes.is_empty() {
                self.sig_global_by_ir.remove(&ir);
            }
        }
    }

    /// Rebuild the reverse index after `ir` fields change in place.
    fn rebuild_sig_global_index(&mut self) {
        self.sig_global_by_ir.clear();
        for (&node, info) in self.sig_globals.unordered() {
            self.sig_global_by_ir
                .entry(info.ir)
                .or_default()
                .insert(node.index(), node);
        }
    }

    /// The lowest-index node whose lowered signal is `ir`, matching the
    /// former first match of a scan over `sig_globals` in node order.
    fn sig_global_for_ir(&self, ir: usize) -> Option<NodeId> {
        self.sig_global_by_ir
            .get(&ir)
            .and_then(|nodes| nodes.values().next().copied())
    }
}

// ── Collected model info ──────────────────────────────────────────────────────

#[derive(Clone)]
struct SignalInfo {
    global: String,
    width: u32,
    signed: bool,
    two_state: bool,
    real: bool,
    shortreal: bool,
    /// For members of a collapsed inout-net group: `(net C name, driver
    /// slot)`.  `global` is then `<net>.resolved` so every read goes through
    /// the resolution cell; whole-signal writes lower to `llg_net_write`.
    net_driver: Option<(String, usize)>,
    /// Index into [`Codegen::model`].signals.
    ir: usize,
}

#[derive(Clone)]
struct ClockingSampleInfo {
    /// Packed storage the sampler reads: the clocking signal itself, or the
    /// hidden image an expression-backed or real clockvar maintains.
    source: SignalInfo,
    sample: SignalInfo,
}

/// A clockvar whose clocking signal is not one whole packed signal (a select,
/// concatenation, computed or real expression, SV §14.5). A synthetic
/// continuous evaluation keeps `image` equal to the expression, so the
/// ordinary Preponed, Observed and skew-history machinery samples it; a real
/// value is held as its 64-bit `$realtobits` image.
#[derive(Clone)]
struct ClockingExpressionSource {
    variable: NodeId,
    expression: NodeId,
    image: SignalInfo,
    real: bool,
}

/// Clock inferred from an enclosing property or supplied as a sampled-value
/// clocking event. The optional gate is evaluated in the same sampled domain.
#[derive(Clone, Copy)]
pub(super) struct SampledClock {
    pub(super) signal: usize,
    pub(super) posedge: bool,
    pub(super) gate: Option<NodeId>,
}

/// A sampled-value clock source resolved from an explicit, default, global
/// or inferred clocking event: one direct packed-signal edge, or any other
/// legal event list that a synthetic process waits on.
#[derive(Clone)]
pub(super) enum SampledClockSource {
    Edge(SampledClock),
    Events(Vec<EventSpec>),
}

/// An event-driven sampled clock awaiting its synthetic tick process.
struct PendingSampledEventClock {
    /// The sampled clock index, or the hidden signal of a pulse clock.
    clock: usize,
    /// Whether the process pulses an assertion clock signal instead of
    /// recording a sampled-value tick.
    pulse: bool,
    path: String,
    specs: Vec<(IrWaitSrc, IrEdge)>,
    pre_fns: Vec<crate::sim::ir::IrPreFn>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
struct DriverId(u32);

#[derive(Clone, Debug)]
struct StructuralDriverRecord {
    signal: usize,
}

#[derive(Clone)]
struct ProcLocalInfo {
    c_name: String,
    width: u32,
    signed: bool,
    two_state: bool,
    /// Static procedural locals use hidden model storage; automatic locals
    /// remain C block locals and are recreated on each declaration entry.
    static_signal: Option<SignalInfo>,
}

#[derive(Clone)]
struct CaptureBinding {
    storage: StorageRef,
    local: ProcLocalInfo,
}

#[derive(Clone)]
struct CaptureSource {
    info: ProcLocalInfo,
    initial: IrExpr,
    lifetime: StorageLifetime,
    kind: StorageKind,
}

fn storage_kind(width: u32) -> StorageKind {
    if width == 0 {
        StorageKind::Real
    } else {
        StorageKind::Packed
    }
}

/// A lowered unpacked array: a flat C array of `sv4_t` elements plus the
/// per-dimension metadata needed to linearize indices.
#[derive(Clone)]
struct ArrayInfo {
    global: String,
    /// Element vector width in bits.
    elem_width: u32,
    signed: bool,
    real: bool,
    shortreal: bool,
    /// Net elements initialize to Z; variable elements use their type default.
    is_net: bool,
    /// `(left, right)` per declared dimension, in declaration order.
    dims: Vec<(i32, i32)>,
    /// Declaration-initializer constants (`'{…}` pattern) in linear-index
    /// order, when the array is initialized at declaration.
    init: Option<Vec<IrConst>>,
    /// Index into [`Codegen::model`].arrays.
    ir: usize,
}

/// A class property path selected through a computed handle: the property
/// (and its storage until the first alias exists).
/// The state `Codegen::enter_call_operands` saved.
struct CallOperands {
    scope: Option<NodeId>,
    prelude: Option<Vec<IrStmt>>,
    result: Option<NodeId>,
}

#[derive(Clone, Copy, PartialEq)]
enum ReceiverScope {
    /// Evaluated once with the statement.
    Statement,
    /// Evaluated with this operand, which the statement may skip or repeat.
    Operand(NodeId),
    /// Below a nested statement, which is prepared on its own.
    Body,
    /// Of the target of an assignment, evaluated after the nested
    /// assignments the statement runs first and, for an element target,
    /// after the right-hand side (decision EO-D4).
    Target,
}

#[derive(Clone, Copy)]
enum ReceiverAlias {
    UnqualifiedNative(NodeId, usize),
    UnqualifiedContainer(NodeId, usize),
    Native(NodeId),
    Container(NodeId),
}

#[derive(Clone)]
struct ContainerInfo {
    ir: usize,
}

#[derive(Clone)]
struct AggregateMemberInfo {
    member: AggregateMember,
    /// Packed and real leaves use typed signal storage. Strings use the
    /// existing owned-object runtime path; aggregate nodes have neither.
    signal: Option<SignalInfo>,
    object: Option<usize>,
    /// A member array of a column-layout record (RTL-101) is one fixed-array
    /// column instead of one leaf per cell.
    array: Option<ArrayInfo>,
    /// A queue, dynamic or associative member of a module or static record
    /// (SIM-007) is its own container storage.
    container: Option<ContainerInfo>,
    path: Vec<AggregatePathPart>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum AggregatePathPart {
    Member(String),
    Index(i32),
}

/// One leaf of a descriptor-backed native record: its member/index path,
/// runtime item path and scalar type.
#[derive(Clone, Debug, PartialEq)]
struct NativeLeaf {
    path: Vec<AggregatePathPart>,
    items: Vec<u32>,
    ty: crate::sim::ir::IrClassFieldType,
}

/// A queue, dynamic or associative member of a native record (SIM-007).
/// The value's descriptor keeps a null slot for it; each native value owns
/// one companion container of this type instead.
#[derive(Clone)]
struct NativeContainerLeaf {
    path: Vec<AggregatePathPart>,
    /// Item indices of the member's slot in the value.
    items: Vec<u32>,
    element: crate::sim::ir::IrContainerElement,
    kind: crate::sim::ir::IrContainerKind,
}

/// A member array of the minimum column size in a native value without
/// columns: the value's slot holds its items, so it has no companion, and it
/// moves whole to the one container a module record keeps it in.
#[derive(Clone)]
struct NativeFixedLeaf {
    path: Vec<AggregatePathPart>,
    /// Item indices of the member's slot in the value.
    items: Vec<u32>,
    element: crate::sim::ir::IrContainerElement,
    descriptor: TypeDescriptor,
    dimensions: Vec<(i32, i32)>,
}

/// Interned native record type and its declaration-order leaves.
#[derive(Clone)]
struct NativeLayout {
    ty: usize,
    descriptor: TypeDescriptor,
    leaves: Vec<NativeLeaf>,
    /// Container members in declaration order, matching
    /// [`crate::sim::ir::IrNativeValue::companions`] of every value.
    containers: Vec<NativeContainerLeaf>,
    fixed: Vec<NativeFixedLeaf>,
}

#[derive(Clone)]
struct UnpackedAggregateInfo {
    kind: AggregateKind,
    type_identity: Option<String>,
    /// Column layout (RTL-101): whole-record values move leaf by leaf and
    /// never as one packed payload.
    columns: bool,
    members: Vec<AggregateMemberInfo>,
    /// Recursive descriptors are lowered to deterministic leaves only at the
    /// backend boundary. The descriptor itself remains the compatibility and
    /// ownership authority.
    leaves: Vec<AggregateMemberInfo>,
}

fn aggregate_array_member_path(
    layout: &crate::core::db::AggregateLayout,
    name: &str,
    prefix: &[AggregatePathPart],
) -> Option<Vec<AggregatePathPart>> {
    for member in &layout.members {
        let mut member_path = prefix.to_vec();
        member_path.push(AggregatePathPart::Member(member.name.clone()));
        match &member.descriptor.shape {
            TypeShape::FixedArray { .. } if member.name == name => return Some(member_path),
            TypeShape::Aggregate(nested) => {
                if let Some(path) = aggregate_array_member_path(nested, name, &member_path) {
                    return Some(path);
                }
            }
            TypeShape::FixedArray { element, .. } => {
                if let TypeShape::Aggregate(nested) = &element.shape {
                    if let Some(path) = aggregate_array_member_path(nested, name, &member_path) {
                        return Some(path);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// A lowered named event (`event ev;`): its waiter-table C name and index
/// into [`Codegen::model`].events.  Events carry no value — only triggers and
/// waits reference them.
#[derive(Clone)]
struct EventInfo {
    global: String,
    /// Index into [`Codegen::model`].events.
    ir: usize,
}

#[derive(Clone)]
pub(super) struct EventTarget {
    pub(super) declaration: NodeId,
    pub(super) indices: Vec<NodeId>,
    /// The expression selecting an instance `event` property of a class
    /// object (`h.e`, or `e` inside a method); the handle is read from the
    /// object when the operation is issued.
    pub(super) access: Option<NodeId>,
}

/// An element-level select applied after the array index of a
/// `mem[addr][3:0]`-style selection.
#[derive(Clone)]
enum ElemSel {
    /// Whole element.
    Whole,
    /// Part-select `[left:right]` of the element.
    Part(i128, i128),
    /// Bit-select of the element by a runtime index expression.
    Bit(IrExpr),
    /// Indexed part-select with a translated runtime base and constant width.
    Indexed(IrExpr, u32, bool),
}

/// LHS of an assignment to one array element (with optional element-level
/// bit/part select).
#[derive(Clone)]
struct ArrayElemLhs {
    arr: ArrayInfo,
    /// One typed expression per dimension index, in declaration order.
    indices: Vec<IrExpr>,
    elem_sel: ElemSel,
}

/// A call argument bound to one formal: its width/signedness and the arena
/// node of the actual expression (the bound argument, or the formal's default
/// when the call omits it).
struct BoundArg {
    width: u32,
    signed: bool,
    two_state: bool,
    real: bool,
    shortreal: bool,
    string: bool,
    expr: NodeId,
    /// `true` when `expr` is the formal's default expression rather than a
    /// caller-provided argument.  Default expressions are emitted under a
    /// temporary formal-aware context so references to earlier formals resolve
    /// to the bound arguments.
    is_default: bool,
    /// Named-event arguments are handles rather than packed values. They are
    /// resolved into the caller's event object when a task is inlined.
    is_event: bool,
}

#[derive(Copy, Clone, PartialEq)]
enum Pass {
    Comb,
    Links,
    Procs,
}

/// How an assignment LHS touches a collapsed-net member set.
#[derive(Copy, Clone, PartialEq)]
enum MemberWrite {
    /// Not a member.
    None,
    /// Whole-signal write: lowered to `llg_net_write`.
    Whole,
    /// Bit/part/indexed-part/array select write. Constant selected
    /// continuous drivers are mapped to a source-specific slot; procedural
    /// selected writes are rejected by the caller.
    Select,
}

/// Declaration kind targeted by a declaration assignment. True-net drivers
/// and variable initializers have intentionally different scheduling.
#[derive(Copy, Clone)]
enum NetDeclTarget {
    Array,
    Variable,
    TrueNet,
    UnsupportedNet(NetType),
    Unknown,
}

/// What an overloaded update's `OverloadCurrent` operand (IEEE 1800-2009
/// 11.11) stands for while the update's function call is lowered.
#[derive(Clone, Copy, Debug)]
enum OverloadCurrent {
    /// The packed mutation's captured target value (width, signedness).
    Packed(u32, bool),
    /// The target node itself: a side-effect-free native record target that
    /// is read again, like the statement form `A = f(A, B)`.
    Target(NodeId),
}

/// A specify path declaration and the indices of one of its input and one of
/// its output terminals: one module path.
type PathPair = (NodeId, u32, u32);

struct Codegen<'a> {
    origins: Vec<crate::sim::semantic::Origin>,
    db: &'a Db,
    stack_floor: crate::stack::StackFloor,
    /// Ordinary values use 2009 time-literal rounding. Delay expressions
    /// temporarily disable it so their complete expression rounds once.
    round_time_literals: bool,
    /// The model serves VPI applications: every static function result is
    /// a signal, so its return variable is a catalog object (IEEE
    /// 1800-2009 37.37 details 1-3).
    vpi_return_signals: bool,
    /// Names of the user (VPI) system functions the design was compiled
    /// with (`CodegenOptions::user_system_functions`).
    user_system_functions: HashSet<String>,
    /// Set while collecting an always_comb/always_latch sensitivity list:
    /// SV 9.2.2.2.1 "References to class objects and method calls of class
    /// objects do not add anything", so the read walk skips class property
    /// paths, class method receivers and direct class-handle references
    /// (the handle variables included).
    /// Waits and `@*` walk them normally.
    comb_excludes_class_references: std::cell::Cell<bool>,
    /// Model-lifetime native values (static subroutine records) some read
    /// walk named as a dependency: each gets a contents marker
    /// ([`crate::sim::ir::IrNativeValue::marker`], set when the model is finished). Read
    /// walks borrow the lowering state, hence the cell.
    native_value_markers: std::cell::RefCell<std::collections::BTreeSet<usize>>,
    /// Declarations of the subroutines walked so far; every process that
    /// calls one asks.
    subroutine_declarations: std::cell::RefCell<IdMap<NodeId, std::rc::Rc<[NodeId]>>>,
    /// The shapes [`Self::call_shape`] found: a function of the database.
    call_shapes: std::cell::RefCell<IdMap<(NodeId, NodeId), std::rc::Rc<collection::CallShape>>>,
    /// CODEGEN-010 warnings, framed like errors (`error::located`) when
    /// they have a location; `GeneratedModel` splits the frame out.
    warnings: Vec<String>,
    /// The typed IR being built (signals/arrays/functions/processes); the C
    /// renderers in `emit_c` consume it.  During the seam transition the
    /// string emitter below still produces the final text.
    model: IrModel,
    /// Model index of the function whose body is currently being emitted
    /// (`None` outside function bodies); formal reads resolve through it.
    cur_fn_ir: Option<usize>,
    /// FuncTask arena node → call-site resolution metadata (model index,
    /// signature).  Emitted functions only; registered by the prototype walk.
    func_meta: HashMap<NodeId, FuncMeta>,
    /// C linkage name → canonical lowered DPI signature.  Slang diagnoses
    /// conflicting imports in one frontend compilation; this second check
    /// protects the owned/lowered boundary when cloned declarations arrive
    /// through different semantic paths.
    dpi_signatures: HashMap<String, String>,
    /// Open-array DPI import specializations keyed by template function
    /// and the concrete foreign types of the call's actuals.
    dpi_specializations: HashMap<(usize, String), usize>,
    /// Exported C identifier → canonical lowered signature (SV 35.4: one C
    /// entry point serves every scope exporting that identifier).
    dpi_export_signatures: HashMap<String, String>,
    /// Instantiated scope node → `model.dpi_scopes` index (before the
    /// final sort by name in `finish_dpi`).
    dpi_scope_ids: HashMap<NodeId, usize>,
    /// Source file and line → `model.dpi_sites` index.
    dpi_site_ids: HashMap<(String, u32), u32>,
    /// Interned UDP definitions → `model.udp_tables` index, so every
    /// instance of one definition shares a table without rescanning.
    udp_table_indices: HashMap<crate::sim::ir::IrUdpTable, usize>,
    /// Db table identity (the shared `Arc` address, stable while the Db is
    /// borrowed) → `model.udp_tables` index: later instances of a declaration
    /// skip conversion and hashing.
    udp_declaration_indices: HashMap<usize, usize>,
    /// Gate node of each sequential UDP instance to its state index and the
    /// C name of the gate process that publishes its output: the target of
    /// a `vpi_put_value` (38.34) in the VPI catalog.
    udp_gate_processes: HashMap<NodeId, (usize, String)>,
    /// Start value of the delayed driver being initialized: `Some` for a
    /// sequential UDP output with an `initial` value, which is not delayed
    /// (IEEE 1364-2001 8.5); `None` starts at X (decision S2-D4).
    delayed_driver_start: Option<bool>,
    /// Persistent storage for every formal of static subroutines,
    /// keyed by (owning instance, formal declaration).
    static_formals: HashMap<(NodeId, NodeId), SignalInfo>,
    /// Persistent native string storage for static subroutine formals.
    static_string_formals: HashMap<(NodeId, NodeId), usize>,
    /// Native pointer storage for static chandle formals.
    static_chandle_formals: HashMap<(NodeId, NodeId), usize>,
    /// Persistent storage for locals of static delay-bearing tasks. Those
    /// tasks are inlined, so their storage must live outside each call site.
    static_task_locals: HashMap<(NodeId, NodeId), SignalInfo>,
    /// Subroutine specializations keyed by (subroutine, owning instance,
    /// actual signal per static `ref` formal, record bound per native record
    /// `ref` formal); the value is the model function index.
    task_specializations: HashMap<SpecializationKey, usize>,
    /// Virtual families specialized for record bindings: per slot and
    /// binding (formal position, root, member path), each override's
    /// specialization. Slots above the design's are allocated on demand.
    record_ref_families: HashMap<RecordRefFamilyKey, HashMap<NodeId, usize>>,
    /// Bound method and representative function of a virtual-interface
    /// method, by [`RecordRefInterfaceKey`].
    record_ref_interface_methods: HashMap<RecordRefInterfaceKey, (usize, usize)>,
    next_virtual_slot: usize,
    /// Specializations whose bodies are lowered after all call sites exist.
    pending_specializations: Vec<PendingSpecialization>,
    /// Record `ref` formals of the body being lowered that a wait follows
    /// through a marker, with their indices.
    record_ref_markers: HashMap<NodeId, usize>,
    /// Pass switches in lowering order; their networks are numbered after
    /// every process is lowered (`finish_switch_network`).
    pending_switches: Vec<collection::PendingSwitch>,
    /// Nets whose strength can change alone; empty until the first process.
    strength_nets: collection::StrengthNets,
    /// Persistent native string storage for static delay-bearing task locals.
    static_string_task_locals: HashMap<(NodeId, NodeId), usize>,
    /// Persistent native-pointer storage for static chandle locals in
    /// functions and delay-bearing tasks.
    static_task_chandle_locals: HashMap<(NodeId, NodeId), usize>,
    /// Lowering a continuous assignment: a subroutine its expression calls
    /// runs in no thread, so its frame has no `vpiOrigin` (decision
    /// A19-D75).
    continuous_lowering: bool,
    /// All lowered signals, in collection order (deterministic emission).
    signals: Vec<SignalInfo>,
    /// Net/Var arena node → lowered signal info (all instances + gen scopes).
    sig_globals: IdMap<NodeId, SignalInfo>,
    /// Reverse index of `sig_globals`: lowered signal → its nodes, ordered by
    /// node index. Reverse lookups take the first (lowest-index) node, which
    /// keeps them deterministic without sorting every global per lookup.
    sig_global_by_ir: HashMap<usize, BTreeMap<usize, NodeId>>,
    /// First model signal per dependency name (see `signal_names.rs`).
    signal_names: std::cell::RefCell<collection::SignalNameIndex>,
    /// Clocking block variable → synthesized sampled storage and source.
    clocking_samples: HashMap<NodeId, ClockingSampleInfo>,
    /// Expression-backed clockvars whose images are evaluated by synthetic
    /// processes, in declaration order.
    clocking_expression_sources: Vec<ClockingExpressionSource>,
    /// Clocking source signal → largest input skew read from its history.
    clocking_history_ticks: HashMap<usize, u64>,
    /// Canonical lvalues for module `ref` port storage.  A target may be a
    /// whole signal, a packed selection, or one fixed-array element; keeping
    /// the typed lvalue here makes nested ref ports compose without creating
    /// a copy-in/copy-out link.
    reference_signals: HashMap<usize, IrLhs>,
    /// Canonical fixed-array storage for module `ref` array ports.
    reference_arrays: HashMap<usize, usize>,
    /// Canonical object storage for module `ref` string/chandle ports.
    reference_objects: HashMap<usize, usize>,
    /// Ports whose sink shares the source's storage
    /// (`collection/port_aliases.rs`) or whose two nets are one merged
    /// group (`collection/nets/port_merges.rs`); they have no link process
    /// and drive nothing.
    port_aliases: HashSet<NodeId>,
    /// Port sinks may share variable storage (A21-D1..D3): false for a
    /// model that keeps the VPI catalog and for the SDF target scan.
    collapse_ports: bool,
    /// Net port sinks may share the storage of a source net (A21-D2):
    /// false for `--vpi-port-delays` and the SDF target scan.
    alias_net_ports: bool,
    /// Some port sink shares variable storage.
    shared_variable_ports: bool,
    /// Some call binds a class event property to a `ref` event formal.
    class_event_ref_bound: bool,
    /// Some wait reads a class event property's identity.
    class_event_identity_read: bool,
    /// Input and output net ports may merge into one group
    /// (`collection/nets/port_merges.rs`): false for `--vpi-port-delays` and
    /// the SDF target scan.
    merge_ports: bool,
    /// Slot-bit bound of a shared electrical run
    /// (`collection/net_partition.rs`); tests lower it.
    shared_run_slot_bits: u64,
    /// Ports a previous lowering showed must keep their link.
    port_collapse_exclusions: HashSet<NodeId>,
    /// The subroutines, with their bodies, that the design reaches through
    /// statically known calls, built on first use: port collapse and the
    /// process checks both read them (`collection/processes.rs`).
    called_subroutines: std::cell::OnceCell<std::rc::Rc<[(NodeId, NodeId)]>>,
    design_nodes: std::cell::OnceCell<std::rc::Rc<[NodeId]>>,
    global_clocking_blocks: std::cell::OnceCell<HashMap<NodeId, Vec<NodeId>>>,
    /// The members of each enum type (`expressions/casts.rs`).
    enum_constants: std::cell::OnceCell<HashMap<TypeId, std::rc::Rc<[NodeId]>>>,
    /// The variables that targets outside a function's own body name
    /// (`static_return_requires_signal`), collected on first use.
    outside_targets: std::cell::OnceCell<HashSet<NodeId>>,
    /// The member paths written through a virtual-interface handle, built
    /// on first use: port collapse and the virtual-interface checks both
    /// read them (`collection/virtual_interfaces.rs`).
    virtual_interface_write_paths: std::cell::OnceCell<Vec<NodeId>>,
    /// Converting net ports and the strength readers of their sinks
    /// (`collection/nets/port_merges.rs`, T1-D13).
    strength_links: collection::StrengthLinks,
    /// Single-driver nets kept as plain storage
    /// (`collection/nets/plain_nets.rs`).
    plain_nets: collection::PlainNets,
    /// Record types stored as columns by the design's selections, beyond
    /// those their shape puts in column layout.
    record_column_types: HashSet<TypeId>,
    /// Paths of the container members of the record a pattern is being
    /// flattened for: a container takes its whole pattern value.
    pattern_stops: Vec<Vec<AggregatePathPart>>,
    /// Collapsed net ports with a time-zero observer of the sink, and the
    /// root storage whose start the lowered model must show to be all X.
    port_start_checks: Vec<(NodeId, usize)>,
    /// The sink declarations of the storage-sharing `port_aliases`.
    port_alias_sinks: HashSet<NodeId>,
    object_globals: IdMap<NodeId, usize>,
    scope_object_names: HashMap<String, HashMap<String, usize>>,
    /// Nominal class declaration → execution-IR layout index.
    class_nodes: IdMap<NodeId, usize>,
    /// Class method declaration → virtual dispatch slot.
    method_virtual_slots: HashMap<NodeId, usize>,
    /// The methods of each virtual slot with their classes, in class order
    /// ([`Codegen::virtual_family`]).
    virtual_slot_methods: HashMap<usize, Vec<(NodeId, NodeId)>>,
    /// The class methods with their classes, by name and then in class order,
    /// built on first use ([`Codegen::methods_named`]).
    methods_by_name: std::cell::OnceCell<Vec<(NodeId, NodeId)>>,
    /// The declarations that a `disable` statement names, built on first use.
    disable_targets: std::cell::OnceCell<HashSet<NodeId>>,
    /// Class property declaration → `(layout index, field index)` for
    /// non-static properties.
    class_fields: IdMap<NodeId, (usize, usize)>,
    /// Class-property and interface-member reads of the expression whose
    /// wait dependencies are being collected (`with_dynamic_reads`), or the
    /// virtual-interface member reads of an implicit sensitivity
    /// (`with_interface_reads`).
    dynamic_reads: HashMap<NodeId, Vec<IrDependency>>,
    /// Set while `with_dynamic_reads` runs its read walk: the class container
    /// properties a called body reads are then named by native accesses the
    /// walk over that body collected, not by the container's own markers.
    dynamic_read_walk: bool,
    /// Located errors for virtual-interface reads that an implicit
    /// sensitivity cannot observe, raised only if the read walk reaches them
    /// (`with_interface_reads`).
    dynamic_read_errors: HashMap<NodeId, String>,
    /// Class variables with declaration-time `new(...)` initializers are
    /// deferred until class methods have prototypes and can be called.
    class_object_initializers: Vec<(NodeId, usize, NodeId, String)>,
    /// Semaphore variables with declaration-time `new(...)` initializers are
    /// deferred until the generated runtime process starts.
    semaphore_initializers: Vec<(NodeId, usize, NodeId, String)>,
    /// `(declaration, object, initializer, path)` of module, package and
    /// `$unit` strings whose value calls a subroutine, lowered after every
    /// body into the static schedule.
    string_object_initializers: Vec<(NodeId, usize, NodeId, String)>,
    /// `(declaration, native value, initializer, path)` of static
    /// subroutine records with native members, lowered into the static
    /// schedule after every body; the set keeps a body lowered more than
    /// once from queuing again.
    native_record_initializers: Vec<(NodeId, usize, NodeId, String)>,
    native_record_initialized: HashSet<NodeId>,
    /// Declaration identity -> label of the instance whose initialization
    /// RNG seeds the objects its static handle initializer creates.
    initializer_random_scopes: HashMap<u32, String>,
    /// Some code calls `process::self()`: static initializers that call
    /// anything then name their scope, whose initialization process
    /// `self()` returns there (S13-D7).
    process_self_used: bool,
    /// Mailbox variables with declaration-time `new(...)` initializers use
    /// the same time-zero ordering, but are constructed by the mailbox
    /// runtime rather than a user class constructor.
    mailbox_object_initializers: Vec<(NodeId, usize, NodeId, String)>,
    /// Receiver used while lowering a class property's default expression or
    /// constructor body during a fresh allocation.
    class_init_receiver: Option<IrChandleExpr>,
    /// Receiver of the method whose `fork ... join_none` branch is being
    /// lowered when the branch is detached from the function's activation
    /// (a function or constructor branch runs with no subroutine context);
    /// the branch reads the handle it captured. See [`Codegen::method_receiver`].
    fork_branch_receiver: Option<IrChandleExpr>,
    /// Constructed covergroup declaration → its lowering (SIM-044).
    covergroups: HashMap<NodeId, coverage::CovergroupLowering>,
    /// Elaborated covergroup declaration → `model.coverage_types` index.
    coverage_types: HashMap<coverage::CoverageTypeKey, usize>,
    /// Built-in `option`/`type_option` members of every covergroup,
    /// coverpoint and cross (19.10) -> their owners.
    coverage_option_vars: HashMap<NodeId, coverage::CoverageOptionOwner>,
    /// Immediate and deferred assertion statements lowered so far, by
    /// identity: the assertion coverage items besides the concurrent
    /// assertions (IEEE 1800-2009 40.2.2).
    immediate_assertion_items: BTreeMap<u64, coverage::ImmediateAssertionItem>,
    /// The design calls a coverage access function of 40.3.2.
    coverage_api_used: bool,
    /// Storage that `$monitor` reports mark at each write (FIN-001 O2).
    monitor_reads: statements::nba_merge::MonitorReads,
    /// The statement and toggle coverage the model carries (40.2.2).
    code_coverage: coverage::CodeCoveragePlan,
    /// Statement coverage entity of each statement node, and the nodes in
    /// entity order.
    statement_entities: HashMap<NodeId, u32>,
    statement_entity_order: Vec<NodeId>,
    /// Nonzero while lowering a statement that must stay one statement (a
    /// deferred assertion action): it gets no statement coverage hit.
    statement_hits_suppressed: u32,
    /// The instance hierarchy of `$coverage_*` scopes, built on first use.
    coverage_instances: Option<coverage::CoverageInstances>,
    /// Subroutine → covergroups its block event samples `(group, begin)`.
    coverage_block_events: HashMap<NodeId, Vec<(NodeId, bool)>>,
    /// Subroutines whose bodies received their block-event samplers.
    coverage_block_events_applied: HashSet<NodeId>,
    /// While a covergroup body or option lowers: its instance class and
    /// object, which covergroup arguments are read through.
    coverage_scope: Option<(usize, IrChandleExpr)>,
    /// While a covergroup body lowers: `ref` formal → bound actual.
    coverage_ref_actuals: HashMap<NodeId, NodeId>,
    /// Top-level unpacked aggregate variables lowered to member storage.
    unpacked_aggregates: HashMap<NodeId, UnpackedAggregateInfo>,
    /// The same aggregates by scope path and declared name
    /// (`aggregate_declared_in`).
    aggregates_by_scope: HashMap<String, HashMap<&'a str, Vec<NodeId>>>,
    /// The most separators in one of those scope paths.
    aggregate_scope_separators: usize,
    /// Synthetic owned string objects for recursive aggregate leaves. The
    /// key uses declaration identity and canonical member/index path, never a
    /// display spelling or frontend pointer.
    aggregate_objects: HashMap<(NodeId, String), usize>,
    /// Whether any record uses column layout; keeps column lookups off the
    /// common array-resolution path otherwise.
    record_columns: bool,
    /// Column-layout record formals, results and locals of subroutines.
    activation_records: HashMap<NodeId, collection::RecordValue>,
    /// Array metadata of subroutine record member-array columns.
    record_array_infos: HashMap<usize, ArrayInfo>,
    /// Set while a column-layout record result call is lowered as an
    /// assignment source, the only context that supplies its result columns.
    record_call_result: bool,
    /// A whole tagged-union member array whose tag the enclosing assignment
    /// already checks, so its operand needs no check of its own.
    record_guarded_source: Option<NodeId>,
    /// Declarations of the lexical storage of whole-value pattern bindings
    /// beyond packed capacity, made while one procedural statement is
    /// lowered and placed before it; `None` outside procedural statements.
    record_binding_declarations: Option<Vec<IrStmt>>,
    /// Native record declarations (formals, results, locals) → type layout.
    native_layouts: HashMap<NodeId, NativeLayout>,
    /// `(instance, declaration)` → native value storage.
    native_storage: HashMap<(NodeId, NodeId), usize>,
    /// Container storage of subroutine formals, results and locals, keyed by
    /// (instance, declaration).
    subroutine_containers: IdMap<(NodeId, NodeId), usize>,
    /// Set while lowering a container-result call whose result storage the
    /// caller appends (`lower_container_result_into`).
    container_result_call: bool,
    /// Statements that build container operands before the statement being
    /// lowered, open only for statements that evaluate their operands once
    /// (assignments and system-task calls).
    container_call_prelude: Option<Vec<IrStmt>>,
    /// The statement being lowered and the statements that run an
    /// expression-form `try_put`/`try_get` of an aggregate or selected
    /// operand before it (SIM-017); open only for statements that evaluate
    /// it once (assignments, system-task calls and `if` conditions).
    mailbox_statement_prelude: Option<(NodeId, Vec<IrStmt>)>,
    /// Queue and dynamic-array members of container record elements named
    /// by the statement being lowered, by element node and member path
    /// suffix → the lexical container staging each
    /// (`stage_element_members`).
    staged_element_members: HashMap<(NodeId, String), usize>,
    /// The nodes whose lowering binds a staged member that an effect of the
    /// statement precedes (decision EO-D4), through
    /// `placed_interface_bindings`.
    placed_member_starts: Vec<NodeId>,
    /// The placed member bindings that an alternative of a conditional
    /// operator assigned to a queue or dynamic array ran, by alternative,
    /// for its further lowerings (`ContainerConditional`); cleared with
    /// `placed_member_starts`.
    repeated_member_bindings: HashMap<NodeId, Vec<IrStmt>>,
    /// The located error of a placed member binding that the lowering of its
    /// start node did not run, reported by the statement being lowered.
    unplaced_member: Option<String>,
    /// Nested container elements (`qq[i]`, `sq[k]`) named by the statement
    /// being lowered, by select node → the lexical container staging each
    /// (`stage_element_members`).
    staged_nested_elements: HashMap<NodeId, usize>,
    /// Staged-element sets of expressions staged inside a staged statement,
    /// innermost last.
    inner_stagings: Vec<Vec<NodeId>>,
    /// Whether the statement being staged left a called selector to the lazy
    /// operand holding it.
    deferred_selectors: std::cell::Cell<bool>,
    /// The answers of `expansion_levels`.
    expansion_levels: std::cell::RefCell<IdMap<NodeId, u32>>,
    /// While the elements of a lazy operand that names no nested array selected
    /// by a call are collected.
    no_called_selectors: std::cell::Cell<bool>,
    /// Values evaluated before their statement's nested array is bound, by
    /// source node (`hoist_assignment_source`).
    hoisted_values: HashMap<NodeId, HoistedValue>,
    /// The source node of the statement's hoisted value.
    hoisted_source: Option<NodeId>,
    /// Nested assignment operators that run before the other operands of
    /// their expression (decision EO-D1), with whether a lowering has read
    /// the value each left (`Codegen::hoist_assignments`).
    hoisted_assignments: HashMap<NodeId, bool>,
    /// The statement being prepared and the nested assignments it will run
    /// before its other operands, for the evaluation-order walks of its
    /// stagings.
    pending_hoists: Option<(NodeId, Vec<NodeId>)>,
    /// Whether any container element type holds a record with a queue or
    /// dynamic-array member (or nests a container), so expressions may need
    /// read-only element staging; false keeps the scan off every other
    /// design.
    element_staging_possible: bool,
    /// Set while the arguments of `$monitor`/`$strobe` are lowered: they are
    /// read again when the report prints, so no operand may be copied into a
    /// statement prelude.
    deferred_display_args: bool,
    /// Statements the report evaluator runs before reading its arguments:
    /// the temporaries of container actuals that need building.
    deferred_prelude: Vec<IrStmt>,
    /// Staging container of a nested element → the nested container type,
    /// which no declaration names.
    staged_container_types: HashMap<usize, TypeDescriptor>,
    /// Temporary container → container whose declaration types it.
    container_types_like: HashMap<usize, usize>,
    /// Member reads of native tagged unions being lowered without their tag
    /// check, so the checked wrapper can reuse the ordinary leaf lowering.
    native_tagged_bypass: HashSet<NodeId>,
    /// Native value → declaration whose layout describes it.
    native_value_layouts: HashMap<usize, NodeId>,
    /// Native values no source construct names.
    native_temporaries: HashSet<usize>,
    /// Native values whose members some call binds to `ref` formals through
    /// retained references ([`crate::sim::ir::IrNativeValue::ref_rooted`]).
    ref_rooted_values: HashSet<usize>,
    /// Native values passed whole to a `ref` formal, with the formal: they
    /// are `ref_rooted` when that formal's values are.
    whole_ref_actuals: Vec<(usize, NodeId)>,
    /// Native declarations of the subroutine instance being lowered.
    native_roots: IdMap<NodeId, usize>,
    /// Native record `ref` formals of the specialization being lowered, each
    /// bound to declaration-owned record storage (SIM-008).
    record_ref_aliases: HashMap<NodeId, RecordRefBinding>,
    /// Column values of the formals the specialization being lowered takes
    /// as references to one image ([`RecordRefBinding::cell`]).
    record_ref_cells: HashMap<NodeId, collection::RecordValue>,
    /// Column-form `ref` formals that some call binds to an element holding
    /// native members, each with the layout of that element.
    record_ref_native_layouts: HashMap<NodeId, NativeLayout>,
    /// Formals whose native layout is being built or lowered despite their
    /// column-form type (`record_ref_native_layouts`).
    record_ref_natives: HashSet<NodeId>,
    /// Actuals whose run-time selection the call being lowered fixes to one
    /// element, and the branches the selections so far multiply to.
    record_ref_pins: HashMap<NodeId, collection::RecordRefPin>,
    record_ref_pin_span: usize,
    /// The statement call whose operands are being lowered: where a waited
    /// record `ref` actual that selects no element reports its stop.
    record_ref_call_site: Option<NodeId>,
    /// Shared access names of native leaves, by value and item path.
    native_leaf_symbols: HashMap<(usize, Vec<u32>), String>,
    /// Distinguishes the capture locals of successive native transfers.
    native_copy_sequence: usize,
    /// Element slot a member NBA's target lowers to, with captured indices.
    element_nba_target: Option<crate::sim::ir::IrValueSlot>,
    /// Run-time selectors go to locals even without side effects: a detached
    /// event assignment reads them after the source may have changed.
    native_select_at_issue: bool,
    /// Statements before/after a statement-level call that needs native
    /// argument temporaries; `None` in plain expression contexts.
    native_call_prelude: Option<(Vec<IrStmt>, Vec<IrStmt>)>,
    /// Procedural declaration node → automatic C local or hidden static signal.
    /// Procedural declaration node -> automatic C local or hidden static
    /// signal for the currently lowered process context.
    proc_locals: IdMap<NodeId, ProcLocalInfo>,
    /// Automatic string locals used by foreach string-key iterators. Native
    /// strings have a distinct C representation and therefore do not fit the
    /// packed/real `ProcLocalInfo` table.
    proc_string_locals: HashMap<NodeId, String>,
    /// Automatic mailbox handles declared in a process body. Mailboxes use
    /// native runtime pointers, so they are kept separate from packed locals.
    proc_mailbox_locals: HashMap<NodeId, String>,
    /// Persistent mailbox objects for static procedural declarations, keyed
    /// by elaborated instance and declaration identity.
    proc_mailbox_static_objects: HashMap<(NodeId, NodeId), usize>,
    /// Automatic process handles declared inside a process body. Process
    /// identities use the runtime's reference-counted handle ABI rather than
    /// packed/real process-local storage.
    proc_process_locals: HashMap<NodeId, String>,
    /// Persistent process-handle objects for static procedural declarations,
    /// keyed by elaborated instance and declaration identity.
    proc_process_static_objects: HashMap<(NodeId, NodeId), usize>,
    /// Automatic semaphore locals declared in process bodies.
    proc_semaphore_locals: HashMap<NodeId, String>,
    /// Lowering a fork branch of a function: it outlives the activation of
    /// its function and may run in several at once, so a handle declared in
    /// a block of the branch is a local of the branch
    /// (`proc_semaphore_locals`), never one model object.
    detached_function_branch: bool,
    /// Persistent semaphore objects for static procedural declarations,
    /// keyed by elaborated instance and declaration identity.
    proc_semaphore_static_objects: HashMap<(NodeId, NodeId), usize>,
    /// Hidden static process-local storage keyed by elaborated instance and
    /// declaration. A declaration node is shared by module instances, while
    /// its static lifetime is per elaborated instance.
    proc_local_instances: IdMap<(NodeId, NodeId), ProcLocalInfo>,
    /// Parent-declaration bindings active while one fork branch is lowered.
    /// The typed storage descriptor remains the semantic identity; `local` is
    /// only the branch emitter's private C spelling.
    capture_locals: IdMap<NodeId, CaptureBinding>,
    /// Legacy storage for scalar declaration-initializer fills that need a
    /// collapsed-net driver slot. True-net declarations now lower as
    /// continuous processes, so ordinary wire/tri entries do not use it.
    net_inits: Vec<(String, usize, IrConst)>,
    /// Initial contributions of delayed drivers, applied after storage defaults.
    delayed_driver_inits: Vec<crate::sim::ir::IrInitStep>,
    /// Runtime-valued net delays: (net group, declaring net, its delay).
    /// Each gets an updater process before any driver process.
    runtime_net_delays: Vec<(usize, NodeId, DriverDelay)>,
    /// All lowered arrays, in collection order (deterministic emission).
    arrays: Vec<ArrayInfo>,
    /// Array arena node → lowered array info.
    array_globals: IdMap<NodeId, ArrayInfo>,
    /// Dynamic arrays, queues, and associative arrays use owned runtime
    /// storage and never alias fixed unpacked-array storage.
    container_globals: IdMap<NodeId, ContainerInfo>,
    /// Declared `[left:right]` range of one-dimensional fixed handle arrays
    /// stored as fixed-size container views, keyed by container index. Their
    /// HDL indices are normalized to storage positions at every access.
    fixed_view_ranges: HashMap<usize, (i32, i32)>,
    /// Declared dimensions of multidimensional fixed class properties of
    /// packed words, stored as fixed-size containers of all their cells in
    /// declaration (row-major) order, keyed by container index.
    fixed_view_dims: HashMap<usize, Vec<(i32, i32)>>,
    /// Resizable-container declaration patterns are lowered after all
    /// functions and processes exist, so nonconstant elements use the same
    /// expression/capture machinery as procedural assignments.
    container_initializers: Vec<(NodeId, usize)>,
    /// Class container properties selected through an explicit handle
    /// (`h.q`), keyed by the selecting path expression: receiver-qualified
    /// aliases of the property's container (SIM-011).
    receiver_containers: HashMap<NodeId, usize>,
    /// The queue whose last index `$` stands for while a memory-task slice
    /// bound is lowered (IEEE 1800-2009 7.10.1); `None` elsewhere.
    queue_end: Option<usize>,
    /// Native record class properties by declaration: their per-object
    /// value (SIM-011).
    class_native_fields: HashMap<NodeId, usize>,
    /// Class display layouts for `%p` are being or have been built.
    pattern_classes_started: bool,
    /// Native record class properties selected through an explicit handle,
    /// keyed by the selecting path expression: receiver-qualified aliases.
    receiver_native_values: HashMap<NodeId, usize>,
    /// Implicit iterator binding while lowering an array-method `with`
    /// expression: declaration identity plus the packed source element and
    /// index types.
    container_iterator: Option<ContainerIterator>,
    /// Iterator bindings of array-method loops lowered in the caller
    /// (SIM-019), innermost last: `item` names the receiver element at the
    /// loop's current key, so outer bindings stay visible to nested methods.
    inline_iterators: Vec<containers::InlineIterator>,
    /// Declared `(left, right)` range of a packed fixed array copied into a
    /// generated-loop temporary, keyed by that temporary, so `item.index`
    /// and index results name declared indices (SIM-019).
    inline_fixed_ranges: HashMap<usize, (i32, i32)>,
    /// Real variables read by `$sampled` outside history domains; each gets
    /// a numeric Preponed snapshot registration at model initialization.
    sampled_real_signals: std::collections::BTreeSet<usize>,
    /// Packed signals a procedural `$sampled` reads, registered for their
    /// Preponed value without clocking history.
    sampled_value_signals: std::collections::BTreeSet<usize>,
    /// Arrays whose cells a `$sampled` argument selects; with the arrays
    /// that history domains and assertions select, they keep a Preponed
    /// cell image (`assertions::mark_sampled_cell_arrays`).
    sampled_cell_arrays: std::collections::BTreeSet<usize>,
    /// Functions a procedural `$sampled` argument calls. Their bodies, and
    /// those of the functions they call, read sampled values too, so the
    /// signals and arrays they read are registered once every body is
    /// lowered (`assertions::sampled_body_reads`).
    sampled_callees: std::collections::BTreeSet<usize>,
    /// Lexical bindings for fixed-array reduction maps, keyed by declaration
    /// identity so nested `with` expressions can retain outer iterators.
    fixed_method_iterators: IdMap<NodeId, FixedMethodIterator>,
    /// Method callback helpers are discovered while expression lowering, but
    /// attach to the owning process/function only after its body is complete.
    pending_container_pre_fns: Vec<crate::sim::ir::IrPreFn>,
    /// Fixed-array declaration assignments whose RHS is not a static constant
    /// pattern, lowered after every array and container has been collected.
    /// They join the static initialization schedule (descriptor storage in
    /// Verilog-2001 keeps an active-region initialization process).
    array_initializers: Vec<(NodeId, NodeId)>,
    /// `(declaration, initializer)` of static column-layout records,
    /// lowered into the static initialization schedule after every body.
    record_initializers: Vec<(NodeId, NodeId)>,
    /// Procedural-block records with declaration-owned leaf storage →
    /// owning instance or generate-scope path.
    block_records: HashMap<NodeId, String>,
    /// `(declaration, initializer, path)` of static procedural-block
    /// records and of module records whose initializer is not a leaf-wise
    /// pattern, lowered as record assignments into the static schedule
    /// after every body.
    record_statement_initializers: Vec<(NodeId, NodeId, String)>,
    /// Procedural-block strings, chandles and class handles (a model object,
    /// or a local of each activation) → owning instance or generate-scope
    /// path.
    block_natives: HashMap<NodeId, String>,
    /// The declaration statement of each automatic block string, handle or
    /// event that lives in its activation (`collect_block_native`).
    block_activation_locals: HashMap<NodeId, NodeId>,
    /// Automatic block records that live in their activation
    /// (`collect_block_record`) → their native value. Process bodies name
    /// them through `native_roots`.
    block_activation_records: IdMap<NodeId, usize>,
    /// `(declaration, initializer, path)` of static procedural-block
    /// strings and handles, lowered into the static schedule.
    block_native_initializers: Vec<(NodeId, NodeId, String)>,
    /// Static named events with a declaration initializer: the declaration,
    /// the initializer and the scope path.
    event_initializers: Vec<(NodeId, NodeId, String)>,
    /// All lowered named events, in collection order (deterministic emission).
    events: Vec<EventInfo>,
    /// NamedEvent arena node → lowered event info.
    event_globals: HashMap<NodeId, EventInfo>,
    /// The argument expressions of each VPI call site, by site index, from
    /// which a model generated for VPI applications builds their expression
    /// objects (IEEE 1800-2009 37.38).
    vpi_call_args: Vec<Vec<NodeId>>,
    /// The statement blocks that are VPI scopes and the generated names of
    /// the unnamed ones (IEEE 1800-2009 37.12), built on first use.
    vpi_scopes: std::cell::OnceCell<collection::VpiScopeIndex>,
    /// Automatic named events declared in subroutine bodies: the binding
    /// name of their activation-owned handle (`IrStmt::EventDeclare`).
    local_event_handles: HashMap<NodeId, String>,
    /// Automatic variables shared with fork branches through activation
    /// frames, and all automatic variables that any fork branch names outside
    /// its own scope (computed once, syntactically; see `fork_sets`).
    fork_sets: Option<(HashSet<NodeId>, HashSet<NodeId>)>,
    /// Whether a task leads to a `disable`, where that is decided.
    task_disables: std::cell::RefCell<IdMap<NodeId, bool>>,
    /// What each fork branch names outside itself, by its statement.
    branch_references:
        std::cell::RefCell<HashMap<NodeId, std::rc::Rc<collection::BranchReferences>>>,
    /// Declarations lowered as `IrStmt::SharedLocal`.
    shared_locals: HashSet<NodeId>,
    /// Event-array declaration and linear element index → lowered event info.
    event_elements: HashMap<(NodeId, u64), EventInfo>,
    /// Named-event array declaration → descriptor index in the IR event table.
    event_arrays: HashMap<NodeId, usize>,
    /// (signal info, constant) declaration-initializer fills for scalar
    /// variable-like net objects (`reg y = 0;`), applied in `main()` before
    /// any process runs (mirrors the array declaration-initializer handling).
    scalar_inits: Vec<(SignalInfo, IrConst)>,
    /// (signal info, constant) declaration-initializer fills for scalar
    /// variables whose initializer is captured in `Db::vars_init` (`logic
    /// l = 1'b0;`, `int x = 5;`), applied in
    /// `main()` after the net-decl fills and before any process runs.
    var_inits: Vec<(SignalInfo, IrConst)>,
    /// Typed declaration initializers whose value is evaluated at the
    /// recorded scheduling phase. These are kept separate from constant
    /// storage fills so runtime-dependent initializers never fall back to
    /// compile-time evaluation.
    declaration_inits: Vec<IrInitialization>,
    /// Scalar declaration initializers deferred until subroutine metadata or
    /// bound child/interface signal storage is available. Each tuple is
    /// `(declaration, initializer, owning instance, resolved storage)`.
    deferred_declaration_inits: Vec<(NodeId, NodeId, NodeId, SignalInfo)>,
    /// Static declaration initializers whose typed transport is a statement
    /// (descriptor-backed fixed arrays), as `(declaration, body)`.
    declaration_statements: Vec<(u32, IrStmt)>,
    /// `(object, declaration)` of string objects whose `initial` value
    /// joins the static schedule at its declaration's slot.
    object_initializers: Vec<(usize, u32)>,
    /// Declaration identity -> collection-time declaration order, the
    /// tie-break of the static initialization schedule.
    initializer_order: HashMap<u32, usize>,
    /// Declaration identity -> source initializer expressions, whose calls
    /// select the static-effect checks (`initialization/effects.rs`).
    initializer_sources: HashMap<u32, Vec<NodeId>>,
    /// Deferred statements a static initializer can reach (SV 13.4.4).
    static_effect_sites: HashMap<NodeId, initialization::effects::StaticEffectSite>,
    /// Subroutines with such a statement or a call that reaches one.
    static_effect_reaching: HashSet<NodeId>,
    /// ContAssign arena nodes already collected as scalar variable
    /// declaration initializers; skipped at emission. True-net declaration
    /// assignments remain event-driven continuous-assignment processes.
    scalar_init_ca: HashSet<NodeId>,
    /// instance/gen-scope path → (array name → info), for name fallback.
    scope_array_names: HashMap<String, HashMap<String, ArrayInfo>>,
    /// Param arena node → resolved value.
    param_vals: HashMap<NodeId, Val>,
    /// instance/gen-scope path → (signal name → info), for name fallback.
    scope_sig_names: HashMap<String, HashMap<String, SignalInfo>>,
    /// FuncTask arena node → emitted C function name.
    func_names: HashMap<NodeId, String>,
    func_labels: HashMap<NodeId, String>,
    /// Readable name of the instantiated scope declaring each subroutine
    /// (the `svScope` name of DPI declarations, SV Annex H.9.2).
    func_scope_labels: HashMap<NodeId, String>,
    /// Raw source components, separate from historical display-path spelling.
    c_paths: HashMap<String, Vec<String>>,
    /// Instance, runtime-environment or generate-scope node → its lowering
    /// path (e.g. `top.u0`, `top.g_0_`).
    scope_paths: IdMap<NodeId, String>,
    display_paths: HashMap<String, String>,
    /// Instance, runtime-environment and generate-scope node for each
    /// lowering path; resolves `%l` for formats lowered by path alone.
    scope_nodes: HashMap<String, NodeId>,
    /// Current function/task body context while emitting one (`None` in
    /// process and continuous-assignment contexts).  Expression and LHS
    /// resolution consult it to map formals, locals and the return variable;
    /// the owning [`EmitCtx`] keeps its own copy for statement-level logic.
    func: Option<FuncCtx>,
    /// C expression for the recursion depth at call sites in the current
    /// context (`"0"` in processes, `"depth + 1"` in function bodies).
    depth_arg: String,
    /// Width and signedness of the target of each overloaded update
    /// (IEEE 1800-2009 11.11) whose value is being lowered, innermost last.
    /// Its `OverloadCurrent` operand reads the mutation's captured target.
    overload_current: Vec<OverloadCurrent>,
    /// Handle locals that stand for the computed base of a property access
    /// (`get().v`) while one read-modify-write statement is lowered, so the
    /// base is evaluated once (SV 11.4.1-11.4.2).
    computed_receivers: HashMap<NodeId, IrChandleExpr>,
    /// Property paths selected through a computed handle (`list[i].q`).
    computed_receiver_aliases: HashMap<NodeId, ReceiverAlias>,
    /// Declarations of the computed handles of the statement being lowered.
    receiver_prelude: Vec<IrStmt>,
    /// Declarations of the computed handles of the target of the
    /// assignment being lowered that it locates late
    /// ([`ReceiverScope::Target`]).
    target_receivers: Vec<IrStmt>,
    /// Declarations of computed handles of operands evaluated lazily or
    /// repeatedly, run at each evaluation of the operand.
    receiver_roots: HashMap<NodeId, Vec<IrStmt>>,
    /// The call or select whose operands `call_operand_prelude` collects.
    call_operand_scope: Option<NodeId>,
    /// Statements that fill the arrays of the set being lowered that no
    /// expression can name (`Codegen::with_set_arrays`).
    set_array_prelude: Option<Vec<IrStmt>>,
    /// Statements that build operands of `call_operand_scope` no expression
    /// can name, run where that expression is evaluated.
    call_operand_prelude: Option<Vec<IrStmt>>,
    /// Lexical containers holding the result of a call a method or select
    /// applies to, while that expression is lowered.
    call_result_containers: HashMap<NodeId, usize>,
    /// The operands of `receiver_roots` an expression lowering reached.
    receiver_roots_lowered: HashSet<NodeId>,
    /// Owning module-instance arena node of the current emission context;
    /// used to resolve unbound callees by name.
    inst: NodeId,
    design_name: String,
    proc_seq: usize,
    frame_seq: u32,
    /// Design time precision in ps: the finest precision across every module,
    /// which sets the scheduler tick unit (1 tick = `design_precision_fs` fs).
    design_precision_fs: u64,
    /// Scale of `$unit` code when the compilation unit declares no
    /// `timeunit`/`timeprecision` (see `collect_timescales`).
    unit_default_timescale: Timescale,
    /// The compilation's default time scale (`--timescale`, else 1ns/1ps),
    /// which design elements that declare none take (F2-D3).
    default_timescale: Timescale,
    /// Whole-net continuous assignment node -> synthetic signal index carrying
    /// that wired net driver's distinct runtime slot.
    wired_driver_sites: HashMap<NodeId, usize>,
    /// Clocking output/inout node -> synthetic signal of the net driver that
    /// SV 14.16 creates for it when its clocking signal is a wired net.
    clocking_net_drivers: HashMap<NodeId, usize>,
    /// Lazily built packed C storage name -> (readable signal index, true-net
    /// alias groups) for continuous-driver self-feedback analysis.
    feedback_storage: Option<HashMap<String, (usize, Vec<usize>)>>,
    /// The variables and arrays `release` statements name: their continuous
    /// drivers get redrive rows (SV 10.6.2, `collect_redrives`).
    released_targets: std::collections::BTreeSet<crate::sim::ir::IrRedriveTarget>,
    /// Hidden nets that carry a `disable iff` condition, keyed by instance
    /// and condition node.
    disable_conditions: HashMap<(NodeId, NodeId), usize>,
    /// The same for conditions that name one packed signal, keyed by that
    /// signal: every assertion disabled by it shares one net.
    disable_signal_conditions: HashMap<usize, usize>,
    /// Structural source owner, source node and resolved-group index ->
    /// synthetic signal carrying that source's independent contribution slot.
    /// A source can feed more than one canonical group (for example a
    /// hierarchical port connection), so the group is part of the key rather
    /// than being inferred from a display name. Keep the owning instance in
    /// the key as well: elaborated instances may retain a shared source
    /// identity while their storage and canonical groups remain independent.
    structural_driver_sites: HashMap<(NodeId, NodeId, usize), DriverId>,
    /// `(owner, source)` keys of `structural_driver_sites`, so asking whether a
    /// source drives any group does not scan every site.
    structural_driver_sources: HashSet<(NodeId, NodeId)>,
    /// Typed structural-driver records kept until the model is fully lowered.
    /// The record is the single source of truth for contribution identity;
    /// synthetic signal indices are only an emission detail.
    structural_drivers: Vec<StructuralDriverRecord>,
    /// Additional contribution slots for multi-output primitives whose
    /// outputs land in the same canonical resolved group. The ordinary
    /// source/group key remains terminal zero for compatibility with the
    /// existing structural-driver inventory.
    structural_driver_terminal_sites: HashMap<(NodeId, NodeId, usize, usize), DriverId>,
    /// Model rows of each specify path declaration, for the SDF annotation
    /// targets (`collection/sdf_targets.rs`): the declaration node and its
    /// row (terminal pair and model path indices).
    sdf_path_rows: Vec<(NodeId, crate::sim::sdf::SdfPathRow)>,
    /// The terminal pairs of specify path declarations that an `ifnone`
    /// declaration of the same path replaces (decision A8-D3).
    dropped_path_pairs: HashSet<PathPair>,
    /// Model rows of each timing check declaration.
    sdf_check_rows: Vec<(NodeId, crate::sim::sdf::SdfCheckRow)>,
    /// `$setuphold`/`$recrem` declarations whose limits set the delays of
    /// delayed signals (31.9).
    sdf_delayed_checks: HashSet<NodeId>,
    /// `$sdf_annotate` calls and `--sdf` files read before module paths are
    /// lowered (`collection/sdf_annotations.rs`); `None` without either.
    sdf: Option<Box<collection::SdfState>>,
    /// SDF log files and their contents.
    sdf_logs: Vec<(String, String)>,
    /// Final-block processes (`ProcessKind::Final`) and their function
    /// names, in emission order; `collection/final_order.rs` orders them into
    /// [`IrModel::final_spawns`] instead of the t=0 spawn list.
    final_procs: Vec<(NodeId, String)>,
    /// The design's `$dump*` tasks dump (`CodegenOptions::wave_tasks` or a
    /// driver waveform file); otherwise each lowers to
    /// [`IrStmt::WaveIgnored`] (decision S47-D16).
    dump_tasks: bool,
    /// `$dumpvars` arguments naming a variable, net or array element, checked
    /// against the finished storage catalog.
    wave_variable_targets: Vec<WaveVariableTarget>,
    /// Static subroutine locals and results with signal storage, by
    /// declaration, for the waveform table.
    wave_subroutine_statics: Vec<(NodeId, usize)>,
    /// Static block record leaves: declaration, leaf signal and the leaf's
    /// member path, each member behind the hierarchy separator.
    wave_block_records: Vec<(NodeId, usize, String)>,
    wave_unnamed_blocks: std::cell::OnceCell<HashMap<NodeId, u32>>,
    /// The iterator variables of every `foreach`, each with its `foreach`
    /// statement, built on first use: local collection asks for each node of
    /// every subroutine body.
    foreach_iterators: std::cell::OnceCell<HashMap<NodeId, NodeId>>,
    /// Which nodes hold which, built on first use.
    nesting: std::cell::OnceCell<nesting::Nesting>,
    /// The procedural declarations by name, built on first use.
    lexical_scopes: std::cell::OnceCell<collection::LexicalScopes>,
    /// Assertion action helpers are registered by the runtime and must not
    /// also be spawned as ordinary design processes at time zero.
    assertion_action_procs: HashSet<String>,
    /// Free variables of each checker instance that has them, with the
    /// checker variables its procedures assign (17.7.2; `checkers.rs`).
    checker_free: Vec<checkers::CheckerFree>,
    /// Active free variables per checker instance, from
    /// `plan_free_variables` until `emit_free_variable_sets`.
    free_set_plans: Vec<checkers::FreeSetPlan>,
    /// Source name of each active free variable signal, for diagnostics.
    free_variable_names: HashMap<usize, String>,
    /// Procedural assertion indices of the static assertions of each
    /// procedural checker instance, registered when its instantiation
    /// statement is first lowered (17.3.1; `checkers/procedural.rs`).
    procedural_checker_queues: HashMap<NodeId, Vec<u32>>,
    /// Body of the procedure that instantiates each procedural checker
    /// instance, whose inferred clock `$inferred_clock` defaults take (17.4).
    procedural_checker_bodies: HashMap<NodeId, NodeId>,
    /// `%m` text of the concurrent assertion being lowered (SV 21.2.1.6: its
    /// label names a block around it): the scope reported by its action
    /// blocks and match-item system tasks, which run on hidden host processes
    /// whose own names must not reach the user.
    assertion_display_scope: Option<String>,
    /// Clock inferred while lowering a property or its Reactive action.
    sampled_clock: Option<SampledClock>,
    /// Leading clock of the procedural `expect` just registered; its action
    /// block is lowered inline in the calling process with this clock for
    /// sampled-value functions.
    expect_action_clock: Option<SampledClock>,
    /// Leading clock of the concurrent assertion being lowered, with its
    /// `iff` gate; nested sequence clocks are checked against it.
    assertion_leading_clock: Option<SampledClock>,
    /// Clocking events of the concurrent assertion being lowered whose clock
    /// differs from the clock flowing into them (16.14.2 multiclocking).
    /// Empty for a singly clocked assertion.
    assertion_clock_changes: HashSet<NodeId>,
    /// Body of the procedure being lowered, whose inferred clock (IEEE
    /// 1800-2009 16.15.6) leads its procedural concurrent assertions that
    /// have no clock of their own, ahead of default clocking.
    procedure_body: Option<NodeId>,
    /// Procedural concurrent assertions registered so far, which is the
    /// index of the next one ([`IrAssertion::procedural`]).
    procedural_assertions: u32,
    /// Nodes of the procedural assertion being lowered that read a value its
    /// instance saved when queued (IEEE 1800-2009 16.15.6.1); empty
    /// otherwise.
    queued_values: HashMap<NodeId, assertions::QueuedValue>,
    /// Interned sampled-value clocks and histories (`IrModel::sampled_clocks`
    /// and `sampled_domains`), keyed by their lowered identity so every call
    /// that reads one expression on one clock and gate shares one history.
    sampled_clock_keys: HashMap<String, usize>,
    sampled_domain_keys: HashMap<String, usize>,
    /// Global sampled clock of the last global clocking future function
    /// lowered (IEEE 1800-2009 16.9.4), taken by the enclosing assertion.
    assertion_future_clock: Option<usize>,
    /// Event clocks whose waiting tick process is emitted after lowering.
    sampled_event_clocks: Vec<PendingSampledEventClock>,
    /// Planned assertion clock signals keyed by their source event list and
    /// by their lowered event list.
    assertion_pulse_keys: HashMap<String, usize>,
    /// `$inferred_clock` resolution (16.15.7): the clocks flowing to the
    /// instances being examined (`None` is the assertion statement's own
    /// inferred clock), the statement whose procedure supplies it, the
    /// clocking events already resolved, and the statement's default
    /// disable condition for `$inferred_disable`.
    assertion_inferred_clocks: Vec<Option<SampledClock>>,
    assertion_inferred_origin: Option<NodeId>,
    assertion_inferred_resolved: HashMap<NodeId, SampledClock>,
    assertion_default_disable: Option<Option<NodeId>>,
    /// Lowering code of a checker body where a checker formal stands for
    /// the sampled value of its actual argument (IEEE 1800-2009 17.3):
    /// checker procedures and action blocks, not property expressions or
    /// event controls.
    checker_sampling: bool,
    /// Slang-materialized local assertion declarations currently being
    /// lowered into one sequence graph. The map is scoped to the graph so
    /// every runtime attempt receives an independent slot set.
    assertion_local_bindings: Option<HashMap<NodeId, AssertionLocalBinding>>,
    /// Whether any assertion control task is called in the design, computed
    /// on first use. Immediate assertions query control state only then.
    assertion_controls_used: Option<bool>,
    /// Sequence endpoints by (scope path, sequence declaration or instance
    /// expression), as indices into the model's assertion table.
    sequence_endpoints: HashMap<(String, NodeId), usize>,
    sequence_endpoint_count: usize,
    /// Assertion formal-to-actual bindings active while recursively lowering
    /// an owned named sequence/property instance.
    assertion_formal_actuals: Option<HashMap<NodeId, NodeId>>,
    /// Sampled initializers for local input formals, keyed by their Slang
    /// declaration identity. The final sequence graph orders these by local
    /// slot and evaluates them once when an attempt is created.
    assertion_local_initializers: Option<HashMap<NodeId, IrExpr>>,
    /// A legal sequence match-item call is statement-like even when the
    /// shared expression lowerer represents a void task/function result as X.
    /// Keep that context local so it does not produce a misleading warning.
    lowering_assertion_match_item: bool,
    /// Nesting depth while expanding owned assertion instances. Local formal
    /// capture is only valid for the top-level instance that starts a graph;
    /// delayed or nested invocations need distinct slots and remain a
    /// fail-closed boundary until the IR represents invocation frames.
    assertion_instance_depth: usize,
    /// Whether the current top-level assertion instance begins at sequence
    /// attempt entry. This is paired with `assertion_instance_depth` so a
    /// formal initializer cannot silently be evaluated at graph creation when
    /// the invocation actually starts after a temporal prefix.
    assertion_local_capture_at_attempt_entry: bool,
    /// Local formals of the instance being lowered through its inlined form;
    /// their initialization is a match item, not an attempt-entry capture.
    assertion_inlined_formals: HashSet<NodeId>,
    /// Initialized locals of the enclosing property-level instances.
    assertion_property_locals: Vec<NodeId>,
    /// How the graph being lowered may initialize `assertion_property_locals`.
    assertion_property_local_init: assertion_context::PropertyLocalInit,
    /// Property-level locals the antecedent graph being lowered initializes
    /// whether or not it reads them, so its consequent inherits them.
    assertion_forced_locals: Vec<NodeId>,
    /// Locals of the enclosing property evaluation that the next sequence
    /// graph carries when it has locals of its own, so the evaluation its
    /// match starts still reads them (16.10 local variable flow).
    assertion_carried_locals: Vec<NodeId>,
    /// Canonical virtual-interface type identity → execution descriptor.
    virtual_interface_types: HashMap<String, usize>,
    /// Concrete interface instance → `(descriptor, instance)` binding.
    virtual_interface_instances: HashMap<NodeId, (usize, usize)>,
    /// `(descriptor, member path)` → member slot.
    virtual_interface_members: HashMap<(usize, String), usize>,
    /// `(descriptor, member)` of a member with no packed or real value (a
    /// string, a handle): a virtual interface reaches no such member.
    virtual_interface_unvalued: HashSet<(usize, String)>,
    /// Whether some member path names an unpacked member through a
    /// virtual-interface handle, so statements and expressions may bind
    /// views of it; false keeps the scan off every other design.
    interface_views_possible: bool,
    /// Views bound for the statements and expressions being lowered, by the
    /// member path (`v.a`) that names each (`stage_interface_views`).
    staged_interface_views: HashMap<NodeId, objects::InterfaceView>,
    /// What each open staging of views added, innermost last.
    interface_stagings: Vec<objects::InterfaceStaging>,
    /// Bindings of views through computed handles that run where their use
    /// is evaluated, by the node that use starts at (VM-D1): the lowering
    /// of that node runs them first.
    placed_interface_bindings: HashMap<NodeId, Vec<IrStmt>>,
    /// Views staged for a read walk (`stage_dependency_views`): the handle,
    /// descriptor and storage slot a wait on the view resolves when it arms,
    /// or why no wait can.
    dependency_views: HashMap<crate::sim::ir::IrInterfaceStorage, objects::DependencyView>,
    /// `(descriptor, method name)` → method slot.
    virtual_interface_methods: HashMap<(usize, String), usize>,
    /// Modport view restrictions keyed by descriptor and view name. Each
    /// member entry retains its captured direction for assignment checks.
    virtual_interface_views: HashMap<(usize, String), HashMap<String, DbDirection>>,
    /// Methods explicitly imported/exported by each modport view.
    virtual_interface_view_methods: HashMap<(usize, String), HashSet<String>>,
    /// `(descriptor, nested instance name)` → nested slot, for the nested
    /// interface instances a path selects through a handle (`v.tx`).
    virtual_interface_nested: HashMap<(usize, String), usize>,
    /// Hidden `rand_mode` off bit of each `rand`/`randc` class property
    /// (IEEE 1800-2009 18.8), by declaration.
    rand_mode_bits: HashMap<NodeId, randomization::ModeBit>,
    /// Hidden off bits of the elements of a fixed `rand` handle array the
    /// design calls `rand_mode` on by element, with their count, by
    /// declaration (18.8).
    rand_cell_modes: HashMap<NodeId, (randomization::ModeBit, u32)>,
    /// The `rand` handle arrays selected by `rand_mode` receivers, found
    /// once by the first such array.
    rand_mode_elements: Option<HashSet<NodeId>>,
    /// Hidden cycle state of each packed `randc` class property of at most
    /// 16 bits (18.4.2, S30-D3), with its width, by declaration.
    randc_states: HashMap<NodeId, (randomization::ModeBit, u32)>,
    /// Hidden `constraint_mode` off bit of each constraint block (18.9), by
    /// declaration; an override shares the bit of the root declaration.
    constraint_mode_bits: HashMap<NodeId, randomization::ModeBit>,
    /// Set while lowering the constraints of one randomize problem.
    rand_lowering: Option<randomization::RandLowering>,
    /// The feed function of each shared randomize problem (an object's
    /// class and the variables a call randomizes), by that key.
    rand_feeds: HashMap<randomization::RandFeedKey, usize>,
    /// Randomize feed functions created so far, shared or inline (their C
    /// names are numbered in creation order).
    rand_feed_count: usize,
}

/// Runtime-visible bindings for one array-method `with` expression. A zero
/// index width marks a legal receiver whose index is not representable by the
/// packed callback ABI (for example, a string-key associative array).
#[derive(Clone, Copy)]
struct ContainerIterator {
    node: NodeId,
    item_width: u32,
    item_signed: bool,
    index_width: u32,
    index_signed: bool,
}

#[derive(Clone)]
struct FixedMethodIterator {
    descriptor: TypeDescriptor,
    /// The fixed unpacked dimension traversed by this reduction.  Packed
    /// dimensions of the iterator item and unvisited dimensions of a nested
    /// receiver do not have a live iterator index in this lexical callback.
    dimensions: Vec<(i32, i32)>,
    index_names: Vec<String>,
    item_name: String,
}

#[derive(Clone, Copy)]
struct AssertionLocalBinding {
    slot: u32,
    width: u32,
    signed: bool,
    two_state: bool,
}

impl<'a> Codegen<'a> {
    fn new(semantic: &crate::sim::semantic::SemanticModel<'a>) -> Codegen<'a> {
        let db = semantic.db();
        let default_timescale = Timescale::of(db.default_time_scale());
        Codegen {
            origins: semantic.origins().to_vec(),
            db: semantic.db(),
            stack_floor: crate::stack::StackFloor::current(),
            round_time_literals: db.edition() == LanguageEdition::SystemVerilog2009,
            vpi_return_signals: false,
            user_system_functions: HashSet::new(),
            comb_excludes_class_references: std::cell::Cell::new(false),
            native_value_markers: std::cell::RefCell::new(std::collections::BTreeSet::new()),
            subroutine_declarations: std::cell::RefCell::default(),
            call_shapes: std::cell::RefCell::default(),
            warnings: Vec::new(),
            model: IrModel::new(String::new(), default_timescale.precision_fs)
                .expect("the default timescale has non-zero precision"),
            cur_fn_ir: None,
            func_meta: HashMap::new(),
            dpi_signatures: HashMap::new(),
            dpi_specializations: HashMap::new(),
            dpi_export_signatures: HashMap::new(),
            dpi_scope_ids: HashMap::new(),
            dpi_site_ids: HashMap::new(),
            udp_table_indices: HashMap::new(),
            udp_declaration_indices: HashMap::new(),
            udp_gate_processes: HashMap::new(),
            delayed_driver_start: None,
            static_formals: HashMap::new(),
            static_string_formals: HashMap::new(),
            static_chandle_formals: HashMap::new(),
            static_task_locals: HashMap::new(),
            task_specializations: HashMap::new(),
            record_ref_families: HashMap::new(),
            record_ref_interface_methods: HashMap::new(),
            next_virtual_slot: 0,
            pending_specializations: Vec::new(),
            record_ref_markers: HashMap::new(),
            pending_switches: Vec::new(),
            strength_nets: Default::default(),
            static_string_task_locals: HashMap::new(),
            static_task_chandle_locals: HashMap::new(),
            continuous_lowering: false,
            signals: Vec::new(),
            sig_globals: IdMap::new(),
            sig_global_by_ir: HashMap::new(),
            signal_names: Default::default(),
            clocking_samples: HashMap::new(),
            clocking_expression_sources: Vec::new(),
            clocking_history_ticks: HashMap::new(),
            reference_signals: HashMap::new(),
            port_aliases: HashSet::new(),
            collapse_ports: false,
            alias_net_ports: false,
            shared_variable_ports: false,
            class_event_ref_bound: false,
            class_event_identity_read: false,
            merge_ports: false,
            shared_run_slot_bits: collection::MAX_SHARED_RUN_SLOT_BITS,
            port_collapse_exclusions: HashSet::new(),
            called_subroutines: std::cell::OnceCell::new(),
            design_nodes: std::cell::OnceCell::new(),
            global_clocking_blocks: std::cell::OnceCell::new(),
            enum_constants: std::cell::OnceCell::new(),
            outside_targets: std::cell::OnceCell::new(),
            virtual_interface_write_paths: std::cell::OnceCell::new(),
            strength_links: Default::default(),
            plain_nets: Default::default(),
            record_column_types: HashSet::new(),
            pattern_stops: Vec::new(),
            port_start_checks: Vec::new(),
            port_alias_sinks: HashSet::new(),
            reference_arrays: HashMap::new(),
            reference_objects: HashMap::new(),
            object_globals: IdMap::new(),
            scope_object_names: HashMap::new(),
            class_nodes: IdMap::new(),
            method_virtual_slots: HashMap::new(),
            virtual_slot_methods: HashMap::new(),
            methods_by_name: std::cell::OnceCell::new(),
            disable_targets: std::cell::OnceCell::new(),
            class_fields: IdMap::new(),
            dynamic_reads: HashMap::new(),
            dynamic_read_walk: false,
            dynamic_read_errors: HashMap::new(),
            class_object_initializers: Vec::new(),
            semaphore_initializers: Vec::new(),
            string_object_initializers: Vec::new(),
            native_record_initializers: Vec::new(),
            native_record_initialized: HashSet::new(),
            initializer_random_scopes: HashMap::new(),
            process_self_used: false,
            mailbox_object_initializers: Vec::new(),
            class_init_receiver: None,
            fork_branch_receiver: None,
            covergroups: HashMap::new(),
            coverage_types: HashMap::new(),
            coverage_option_vars: HashMap::new(),
            immediate_assertion_items: BTreeMap::new(),
            coverage_api_used: false,
            monitor_reads: Default::default(),
            code_coverage: Default::default(),
            statement_entities: HashMap::new(),
            statement_entity_order: Vec::new(),
            statement_hits_suppressed: 0,
            coverage_instances: None,
            coverage_block_events: HashMap::new(),
            coverage_block_events_applied: HashSet::new(),
            coverage_scope: None,
            coverage_ref_actuals: HashMap::new(),
            unpacked_aggregates: HashMap::new(),
            aggregates_by_scope: HashMap::new(),
            aggregate_scope_separators: 0,
            aggregate_objects: HashMap::new(),
            record_columns: false,
            activation_records: HashMap::new(),
            record_array_infos: HashMap::new(),
            record_call_result: false,
            record_guarded_source: None,
            record_binding_declarations: None,
            native_layouts: HashMap::new(),
            native_storage: HashMap::new(),
            subroutine_containers: IdMap::new(),
            container_result_call: false,
            container_call_prelude: None,
            mailbox_statement_prelude: None,
            staged_element_members: HashMap::new(),
            placed_member_starts: Vec::new(),
            repeated_member_bindings: HashMap::new(),
            unplaced_member: None,
            staged_nested_elements: HashMap::new(),
            inner_stagings: Vec::new(),
            deferred_selectors: std::cell::Cell::new(false),
            expansion_levels: Default::default(),
            no_called_selectors: std::cell::Cell::new(false),
            hoisted_values: HashMap::new(),
            hoisted_source: None,
            hoisted_assignments: HashMap::new(),
            pending_hoists: None,
            element_staging_possible: false,
            deferred_display_args: false,
            deferred_prelude: Vec::new(),
            staged_container_types: HashMap::new(),
            container_types_like: HashMap::new(),
            native_tagged_bypass: HashSet::new(),
            native_value_layouts: HashMap::new(),
            native_temporaries: HashSet::new(),
            ref_rooted_values: HashSet::new(),
            whole_ref_actuals: Vec::new(),
            native_roots: IdMap::new(),
            record_ref_aliases: HashMap::new(),
            record_ref_cells: HashMap::new(),
            record_ref_native_layouts: HashMap::new(),
            record_ref_natives: HashSet::new(),
            record_ref_pins: HashMap::new(),
            record_ref_pin_span: 1,
            record_ref_call_site: None,
            native_leaf_symbols: HashMap::new(),
            native_copy_sequence: 0,
            element_nba_target: None,
            native_select_at_issue: false,
            native_call_prelude: None,
            proc_locals: IdMap::new(),
            proc_string_locals: HashMap::new(),
            proc_mailbox_locals: HashMap::new(),
            proc_mailbox_static_objects: HashMap::new(),
            proc_process_locals: HashMap::new(),
            proc_process_static_objects: HashMap::new(),
            proc_semaphore_locals: HashMap::new(),
            detached_function_branch: false,
            proc_semaphore_static_objects: HashMap::new(),
            proc_local_instances: IdMap::new(),
            capture_locals: IdMap::new(),
            net_inits: Vec::new(),
            delayed_driver_inits: Vec::new(),
            runtime_net_delays: Vec::new(),
            arrays: Vec::new(),
            array_globals: IdMap::new(),
            container_globals: IdMap::new(),
            fixed_view_ranges: HashMap::new(),
            fixed_view_dims: HashMap::new(),
            container_initializers: Vec::new(),
            receiver_containers: HashMap::new(),
            queue_end: None,
            class_native_fields: HashMap::new(),
            pattern_classes_started: false,
            receiver_native_values: HashMap::new(),
            container_iterator: None,
            inline_iterators: Vec::new(),
            inline_fixed_ranges: HashMap::new(),
            sampled_real_signals: std::collections::BTreeSet::new(),
            sampled_value_signals: std::collections::BTreeSet::new(),
            sampled_cell_arrays: std::collections::BTreeSet::new(),
            sampled_callees: std::collections::BTreeSet::new(),
            fixed_method_iterators: IdMap::new(),
            pending_container_pre_fns: Vec::new(),
            array_initializers: Vec::new(),
            record_initializers: Vec::new(),
            block_records: HashMap::new(),
            record_statement_initializers: Vec::new(),
            block_natives: HashMap::new(),
            block_activation_locals: HashMap::new(),
            block_activation_records: IdMap::new(),
            block_native_initializers: Vec::new(),
            event_initializers: Vec::new(),
            events: Vec::new(),
            event_globals: HashMap::new(),
            vpi_call_args: Vec::new(),
            vpi_scopes: std::cell::OnceCell::new(),
            local_event_handles: HashMap::new(),
            fork_sets: None,
            task_disables: std::cell::RefCell::default(),
            branch_references: std::cell::RefCell::new(HashMap::new()),
            shared_locals: HashSet::new(),
            event_elements: HashMap::new(),
            event_arrays: HashMap::new(),
            scalar_inits: Vec::new(),
            scalar_init_ca: HashSet::new(),
            var_inits: Vec::new(),
            declaration_inits: Vec::new(),
            deferred_declaration_inits: Vec::new(),
            declaration_statements: Vec::new(),
            object_initializers: Vec::new(),
            initializer_order: HashMap::new(),
            initializer_sources: HashMap::new(),
            static_effect_sites: HashMap::new(),
            static_effect_reaching: HashSet::new(),
            scope_array_names: HashMap::new(),
            param_vals: HashMap::new(),
            scope_sig_names: HashMap::new(),
            func_names: HashMap::new(),
            func_labels: HashMap::new(),
            func_scope_labels: HashMap::new(),
            c_paths: HashMap::new(),
            scope_paths: IdMap::new(),
            display_paths: HashMap::new(),
            scope_nodes: HashMap::new(),
            func: None,
            depth_arg: "0".to_string(),
            overload_current: Vec::new(),
            computed_receivers: HashMap::new(),
            computed_receiver_aliases: HashMap::new(),
            receiver_prelude: Vec::new(),
            target_receivers: Vec::new(),
            receiver_roots: HashMap::new(),
            call_operand_scope: None,
            call_operand_prelude: None,
            set_array_prelude: None,
            call_result_containers: HashMap::new(),
            receiver_roots_lowered: HashSet::new(),
            inst: NodeId(0),
            design_name: String::new(),
            proc_seq: 0,
            frame_seq: 0,
            design_precision_fs: default_timescale.precision_fs,
            unit_default_timescale: default_timescale,
            default_timescale,
            wired_driver_sites: HashMap::new(),
            clocking_net_drivers: HashMap::new(),
            feedback_storage: None,
            released_targets: std::collections::BTreeSet::new(),
            disable_conditions: HashMap::new(),
            disable_signal_conditions: HashMap::new(),
            structural_driver_sites: HashMap::new(),
            structural_driver_sources: HashSet::new(),
            structural_drivers: Vec::new(),
            structural_driver_terminal_sites: HashMap::new(),
            sdf_path_rows: Vec::new(),
            dropped_path_pairs: HashSet::new(),
            sdf_check_rows: Vec::new(),
            sdf_delayed_checks: HashSet::new(),
            sdf: None,
            sdf_logs: Vec::new(),
            final_procs: Vec::new(),
            dump_tasks: false,
            wave_variable_targets: Vec::new(),
            wave_subroutine_statics: Vec::new(),
            wave_block_records: Vec::new(),
            wave_unnamed_blocks: std::cell::OnceCell::new(),
            foreach_iterators: std::cell::OnceCell::new(),
            nesting: std::cell::OnceCell::new(),
            lexical_scopes: std::cell::OnceCell::new(),
            assertion_action_procs: HashSet::new(),
            checker_free: Vec::new(),
            free_set_plans: Vec::new(),
            procedural_checker_queues: HashMap::new(),
            procedural_checker_bodies: HashMap::new(),
            free_variable_names: HashMap::new(),
            assertion_display_scope: None,
            sampled_clock: None,
            expect_action_clock: None,
            assertion_leading_clock: None,
            assertion_clock_changes: HashSet::new(),
            procedure_body: None,
            procedural_assertions: 0,
            queued_values: HashMap::new(),
            sampled_clock_keys: HashMap::new(),
            sampled_domain_keys: HashMap::new(),
            assertion_future_clock: None,
            sampled_event_clocks: Vec::new(),
            assertion_pulse_keys: HashMap::new(),
            assertion_inferred_clocks: Vec::new(),
            assertion_inferred_origin: None,
            assertion_inferred_resolved: HashMap::new(),
            assertion_default_disable: None,
            checker_sampling: false,
            assertion_local_bindings: None,
            assertion_controls_used: None,
            sequence_endpoints: HashMap::new(),
            sequence_endpoint_count: 0,
            assertion_formal_actuals: None,
            assertion_local_initializers: None,
            lowering_assertion_match_item: false,
            assertion_instance_depth: 0,
            assertion_local_capture_at_attempt_entry: false,
            assertion_inlined_formals: HashSet::new(),
            assertion_property_locals: Vec::new(),
            assertion_property_local_init: assertion_context::PropertyLocalInit::Unsupported,
            assertion_forced_locals: Vec::new(),
            assertion_carried_locals: Vec::new(),
            virtual_interface_types: HashMap::new(),
            virtual_interface_instances: HashMap::new(),
            virtual_interface_members: HashMap::new(),
            virtual_interface_unvalued: HashSet::new(),
            interface_views_possible: false,
            staged_interface_views: HashMap::new(),
            interface_stagings: Vec::new(),
            placed_interface_bindings: HashMap::new(),
            dependency_views: HashMap::new(),
            virtual_interface_methods: HashMap::new(),
            virtual_interface_views: HashMap::new(),
            virtual_interface_view_methods: HashMap::new(),
            virtual_interface_nested: HashMap::new(),
            rand_mode_bits: HashMap::new(),
            rand_cell_modes: HashMap::new(),
            rand_mode_elements: None,
            randc_states: HashMap::new(),
            constraint_mode_bits: HashMap::new(),
            rand_lowering: None,
            rand_feeds: HashMap::new(),
            rand_feed_count: 0,
        }
    }

    fn origin(&self, node: NodeId) -> crate::sim::semantic::Origin {
        self.origins.get(node.index()).cloned().unwrap_or_else(|| {
            crate::sim::semantic::Origin::Synthetic {
                reason: format!("lowered {}", self.node(node).full_name()),
            }
        })
    }

    /// Which nodes of the design hold which.
    fn nesting(&self) -> &nesting::Nesting {
        self.nesting.get_or_init(|| nesting::Nesting::new(self.db))
    }

    /// The node at `id` (borrowed from the database, not from `self`).
    fn node(&self, id: NodeId) -> &'a crate::core::db::Node {
        self.db.node(id)
    }

    /// The kind of the node at `id` (borrowed from the database).
    fn kind(&self, id: NodeId) -> &'a NodeKind {
        self.db.node_kind(id)
    }

    /// Lowering path of an instance or generate scope, used for global names:
    /// the path it was collected under, else `"top.u0"` for child instances,
    /// the (library-prefix-stripped) name for top instances.
    fn scope_path_of(&self, id: NodeId) -> String {
        if let Some(path) = self.scope_paths.get(&id) {
            return path.clone();
        }
        let path = self.db.instance_path(id);
        if path.is_empty() {
            if self.is_runtime_environment(id) {
                return self.namespace_path(id);
            }
            strip_lib(&self.node(id).name)
        } else {
            path
        }
    }

    /// Lowered info for a Net/Var arena node, if it was collected.
    fn signal_of(&self, id: NodeId) -> Option<&SignalInfo> {
        self.sig_globals.get(&id)
    }

    /// Interface member named by a simple modport port. A modport port
    /// without an explicit expression is a view of the same-named member of
    /// its interface instance (SV 25.5); the modport node's parent is the
    /// modport declaration, whose parent is that instance body.
    fn modport_member(&self, port: NodeId) -> Option<NodeId> {
        self.db.modport_port_direction(port)?;
        // An expression port that only renames a member, `.p(mem)`, views
        // that member itself.
        if let Some(expression) = self.db.modport_port_expression(port) {
            return match self.kind(expression) {
                NodeKind::Expr(ExprKind::Ref {
                    target: Some(member),
                }) => Some(*member),
                _ => None,
            };
        }
        let name = &self.node(port).name;
        let interface = self.node(port).parent()?;
        let interface = self.node(interface).parent()?;
        self.node(interface)
            .children
            .iter()
            .copied()
            .find(|member| {
                self.node(*member).name == *name
                    && matches!(
                        self.kind(*member),
                        NodeKind::Array { .. } | NodeKind::Var { .. } | NodeKind::Net { .. }
                    )
            })
    }

    /// Port expression named by a reference to a modport expression port
    /// `.p(expr)` (SV 25.5.4). The port has no storage of its own: reads,
    /// writes and dependencies all go through the expression, which names
    /// members of the concrete interface instance.
    fn modport_expression_target(&self, node: NodeId) -> Option<NodeId> {
        match self.kind(node) {
            NodeKind::Expr(ExprKind::Ref {
                target: Some(target),
            }) => self.db.modport_port_expression(*target),
            _ => None,
        }
    }

    /// Collected array bound to a reference target, following a simple
    /// modport port to its interface member.
    fn array_target(&self, target: NodeId) -> Option<&ArrayInfo> {
        self.array_globals.get(&target).or_else(|| {
            matches!(self.kind(target), NodeKind::ModPort)
                .then(|| self.modport_member(target))
                .flatten()
                .and_then(|member| self.array_globals.get(&member))
        })
    }

    /// Lowered info for an Array arena node (or a Ref resolving to one), if
    /// the array was collected.
    fn array_of(&self, node: NodeId) -> Option<&ArrayInfo> {
        if let Some(array) = self.array_globals.get(&node) {
            return Some(array);
        }
        if let Some(array) = self.interface_view_array(node) {
            return Some(array);
        }
        if let Some(column) = self.record_column_array(node) {
            return Some(column);
        }
        match self.kind(node) {
            NodeKind::Array { .. } => self.array_globals.get(&node),
            NodeKind::ModPort => self
                .modport_member(node)
                .and_then(|member| self.array_globals.get(&member)),
            NodeKind::Expr(ExprKind::Ref { target }) => target.and_then(|t| self.array_target(t)),
            NodeKind::Expr(ExprKind::HierPath { refs, .. }) => refs
                .first()
                .copied()
                .flatten()
                .or_else(|| refs.last().copied().flatten())
                .and_then(|target| self.array_target(target)),
            NodeKind::Expr(ExprKind::Cast { operand, .. }) => self.array_of(*operand),
            _ => self
                .assigned_target(node)
                .and_then(|target| self.array_of(target)),
        }
    }

    /// Visit every node and select the finest resolved module precision.
    fn walk_files(&mut self, node: NodeId) {
        if matches!(self.kind(node), NodeKind::ModuleInst { .. })
            && !self
                .db
                .checker_instance(node)
                .is_some_and(|checker| checker.unit_time_scale)
        {
            let ts = self.timescale_of_node(node);
            self.design_precision_fs = self.design_precision_fs.min(ts.precision_fs);
        }
        for child in self.db.walk_children(node) {
            self.walk_files(child);
        }
    }
}

// ── Helpers ───────────────────────────────────────────────────────────────────

fn is_real_kind(kind: &str) -> bool {
    matches!(kind, "real" | "shortreal")
}

fn time_exponent_to_fs(exponent: i32) -> u64 {
    // Slang stores a decimal time scale as a base-10 exponent. The standard
    // range is 1fs through 100s, which is 10^0 through 10^17 femtoseconds.
    let Some(power) = exponent
        .checked_add(15)
        .filter(|power| (0..=17).contains(power))
    else {
        return 0;
    };
    10_u64.pow(power as u32)
}

/// SystemVerilog two-state integral types (IEEE 1800-2009 Table 6-8).
fn is_two_state_kind(kind: &str) -> bool {
    matches!(kind, "bit" | "byte" | "shortint" | "int" | "longint")
}

// ── Union-find (collapsed inout-net groups) ───────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum AliasBit {
    Net {
        net: NodeId,
        bit: u32,
    },
    Array {
        owner: NodeId,
        element: u64,
        bit: u32,
    },
}

impl AliasBit {
    fn owner(self) -> NodeId {
        match self {
            Self::Net { net, .. } | Self::Array { owner: net, .. } => net,
        }
    }

    fn bit(self) -> u32 {
        match self {
            Self::Net { bit, .. } | Self::Array { bit, .. } => bit,
        }
    }

    fn net(self) -> Option<NodeId> {
        match self {
            Self::Net { net, .. } => Some(net),
            Self::Array { .. } => None,
        }
    }

    fn sort_key(self) -> (u32, u8, u64, u32) {
        match self {
            Self::Net { net, bit } => (net.0, 0, 0, bit),
            Self::Array {
                owner,
                element,
                bit,
            } => (owner.0, 1, element, bit),
        }
    }
}

fn alias_find(parent: &mut HashMap<AliasBit, AliasBit>, x: AliasBit) -> AliasBit {
    let mut cur = x;
    while parent.get(&cur).copied() != Some(cur) {
        match parent.get(&cur).copied() {
            Some(p) => {
                if let Some(gp) = parent.get(&p).copied() {
                    parent.insert(cur, gp);
                }
                cur = p;
            }
            None => {
                parent.insert(cur, cur);
                return cur;
            }
        }
    }
    cur
}

fn alias_union(
    parent: &mut HashMap<AliasBit, AliasBit>,
    rank: &mut HashMap<AliasBit, u8>,
    a: AliasBit,
    b: AliasBit,
) {
    let ra = alias_find(parent, a);
    let rb = alias_find(parent, b);
    if ra == rb {
        return;
    }
    let (ka, kb) = (
        rank.get(&ra).copied().unwrap_or(0),
        rank.get(&rb).copied().unwrap_or(0),
    );
    if ka < kb {
        parent.insert(ra, rb);
    } else if ka > kb {
        parent.insert(rb, ra);
    } else {
        parent.insert(rb, ra);
        rank.insert(ra, ka + 1);
    }
}

fn find(parent: &mut HashMap<NodeId, NodeId>, x: NodeId) -> NodeId {
    let mut cur = x;
    while parent.get(&cur).copied() != Some(cur) {
        match parent.get(&cur).copied() {
            Some(p) => {
                // Path halving: point at the grandparent.
                if let Some(gp) = parent.get(&p).copied() {
                    parent.insert(cur, gp);
                }
                cur = p;
            }
            None => {
                parent.insert(cur, cur);
                return cur;
            }
        }
    }
    cur
}

fn union(
    parent: &mut HashMap<NodeId, NodeId>,
    rank: &mut HashMap<NodeId, u8>,
    a: NodeId,
    b: NodeId,
) {
    let ra = find(parent, a);
    let rb = find(parent, b);
    if ra == rb {
        return;
    }
    let (ka, kb) = (
        rank.get(&ra).copied().unwrap_or(0),
        rank.get(&rb).copied().unwrap_or(0),
    );
    if ka < kb {
        parent.insert(ra, rb);
    } else if ka > kb {
        parent.insert(rb, ra);
    } else {
        parent.insert(rb, ra);
        rank.insert(ra, ka + 1);
    }
}

/// Scale a raw `#N` tick count from the calling module's time unit to
/// design-precision ticks (`N * unit / precision`).  Products beyond the u64
/// range are rejected instead of silently truncating through the `as u64`
/// cast.
fn scale_delay_ticks(
    raw: u64,
    unit_fs: u64,
    design_precision_fs: u64,
    path: &str,
) -> Result<u64, String> {
    if unit_fs == 0 || design_precision_fs == 0 {
        return Err(format!("delay in `{path}` has an invalid time scale"));
    }
    let scaled = (raw as u128)
        .checked_mul(unit_fs as u128)
        .ok_or_else(|| format!("delay `#{raw}` overflows physical time in `{path}`"))?
        / design_precision_fs as u128;
    if scaled > u64::MAX as u128 {
        return Err(format!(
            "delay `#{raw}` scales past the 64-bit tick range in `{path}`"
        ));
    }
    Ok(scaled as u64)
}

fn checked_select_bounds(
    left: i128,
    right: i128,
    context: &str,
) -> Result<(i64, i64, u32), String> {
    let left =
        i64::try_from(left).map_err(|_| format!("{context} left bound does not fit in 64 bits"))?;
    let right = i64::try_from(right)
        .map_err(|_| format!("{context} right bound does not fit in 64 bits"))?;
    let width = left
        .abs_diff(right)
        .checked_add(1)
        .ok_or_else(|| format!("{context} width overflow"))?;
    if width > u64::from(LLG_MAX_WIDTH) {
        return Err(format!(
            "{context} is too wide ({width} bits; max {LLG_MAX_WIDTH})"
        ));
    }
    Ok((left, right, width as u32))
}

// ── Constant reading ──────────────────────────────────────────────────────────

/// A lowered constant value: see [`crate::sim::ir::IrConst`].  X and Z bits
/// live in separate `x`/`z` limb arrays (x & z == 0), matching the runtime's
/// 4-state split.
///
/// Convert a captured semantic constant and resolved width to an [`IrConst`].
fn read_const_from(vd: &ValueData, size: i32) -> Result<IrConst, String> {
    if let ValueData::Bytes(bytes) = vd {
        return val_to_const(&bytes_to_value(bytes)?);
    }
    match val_from_value_data(vd, size)? {
        Val::Bits(value) => val_to_const(&value),
        Val::Real(value) => Ok(IrConst {
            bits: vec![0],
            x: vec![0],
            z: vec![0],
            width: 0,
            signed: false,
            real: Some(value),
            fill: None,
        }),
        Val::Str(value) => string_to_const(&value),
    }
}

/// Convert a Verilog string constant to its packed, unsigned byte value.
/// The leftmost source character occupies the most-significant byte, as
/// required when a string is used as an integral expression.
fn string_to_const(value: &str) -> Result<IrConst, String> {
    val_to_const(&string_to_value(value)?)
}

fn string_to_value(value: &str) -> Result<elab::Value, String> {
    bytes_to_value(&decode_verilog_string(value)?)
}

fn decoded_string_bytes(value: &ValueData) -> Result<Vec<u8>, String> {
    match value {
        ValueData::Bytes(bytes) => Ok(bytes.clone()),
        ValueData::Str(value) => decode_verilog_string(value),
        _ => Err("string constant has no byte value".to_owned()),
    }
}

fn decoded_string_text(value: &ValueData, context: &str) -> Result<String, String> {
    String::from_utf8(decoded_string_bytes(value)?).map_err(|_| {
        format!("{context} must contain valid UTF-8; arbitrary bytes are supported only as values")
    })
}

fn bytes_to_value(value: &[u8]) -> Result<elab::Value, String> {
    let mut decoded = value.to_vec();
    // An empty packed string has the same 8-bit zero representation used by
    // established Verilog simulators.
    if decoded.is_empty() {
        decoded.push(0);
    }
    let width = decoded
        .len()
        .checked_mul(8)
        .ok_or_else(|| "string constant width overflow".to_string())?;
    if width > LLG_MAX_WIDTH as usize {
        return Err(format!(
            "string constant is too wide ({width} bits; max {LLG_MAX_WIDTH})"
        ));
    }

    let mut bits = Vec::with_capacity(width);
    for byte in decoded {
        for bit in (0..8).rev() {
            bits.push(if byte & (1 << bit) != 0 {
                Bit::One
            } else {
                Bit::Zero
            });
        }
    }
    Ok(elab::Value::from_bits(bits, false))
}

/// Decode legacy source-spelled escapes when the semantic value is textual.
fn decode_verilog_string(value: &str) -> Result<Vec<u8>, String> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'\\' {
            decoded.push(bytes[i]);
            i += 1;
            continue;
        }
        i += 1;
        let escape = *bytes
            .get(i)
            .ok_or_else(|| "string constant ends with an incomplete escape".to_string())?;
        match escape {
            b'n' => {
                decoded.push(b'\n');
                i += 1;
            }
            b't' => {
                decoded.push(b'\t');
                i += 1;
            }
            b'v' => {
                decoded.push(0x0b);
                i += 1;
            }
            b'f' => {
                decoded.push(0x0c);
                i += 1;
            }
            b'a' => {
                decoded.push(0x07);
                i += 1;
            }
            b'\\' | b'"' => {
                decoded.push(escape);
                i += 1;
            }
            b'0'..=b'7' => {
                let mut value = 0u16;
                let mut digits = 0;
                while digits < 3 && i < bytes.len() && matches!(bytes[i], b'0'..=b'7') {
                    value = (value << 3) | u16::from(bytes[i] - b'0');
                    digits += 1;
                    i += 1;
                }
                decoded.push(value as u8);
            }
            b'x' => {
                let first = bytes.get(i + 1).and_then(|b| hex_digit(*b));
                let second = bytes.get(i + 2).and_then(|b| hex_digit(*b));
                let (Some(first), Some(second)) = (first, second) else {
                    return Err("hex string escape requires two digits".to_string());
                };
                decoded.push((first << 4) | second);
                i += 3;
            }
            _ => {
                return Err(format!(
                    "unsupported string escape `\\{}`",
                    char::from(escape)
                ));
            }
        }
    }
    Ok(decoded)
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn val_to_const(v: &elab::Value) -> Result<IrConst, String> {
    if v.width() > LLG_MAX_WIDTH as usize {
        return Err(format!("parameter wider than {LLG_MAX_WIDTH} bits"));
    }
    let nlimbs = v.width().div_ceil(64);
    let mut bits = vec![0u64; nlimbs];
    let mut x = vec![0u64; nlimbs];
    let mut z = vec![0u64; nlimbs];
    for i in 0..v.width() {
        match v.bit_lsb(i) {
            Bit::One => bits[i / 64] |= 1u64 << (i % 64),
            Bit::X => x[i / 64] |= 1u64 << (i % 64),
            Bit::Z => z[i / 64] |= 1u64 << (i % 64),
            Bit::Zero => {}
        }
    }
    Ok(IrConst {
        bits,
        x,
        z,
        width: v.width() as u32,
        signed: v.signed,
        real: None,
        fill: v.fill.map(|bit| match bit {
            Bit::Zero => 0,
            Bit::One => 1,
            Bit::X => 2,
            Bit::Z => 3,
        }),
    })
}

fn decl_value_to_const(value: Val) -> Result<IrConst, String> {
    match value {
        Val::Bits(value) => val_to_const(&value),
        Val::Real(value) => Ok(IrConst {
            bits: vec![0],
            x: vec![0],
            z: vec![0],
            width: 0,
            signed: true,
            real: Some(value),
            fill: None,
        }),
        Val::Str(value) => string_to_const(&value),
    }
}

// ── Shared lowering helpers and statement state ──────────────────────────────

/// Convert a captured semantic constant and resolved width to a `Val`.
fn val_from_value_data(vd: &ValueData, size: i32) -> Result<Val, String> {
    elab::decode_value_data(vd, size).map_err(|error| error.to_string())
}

// ── Statement emission ────────────────────────────────────────────────────────

/// The return-variable context of a function/task being emitted: the C local
/// holding the function-name variable, its width/signedness, and the arena
/// node of the captured return variable.
#[derive(Clone)]
struct RetCtx {
    c_name: String,
    width: u32,
    signed: bool,
    two_state: bool,
    shortreal: bool,
    node: Option<NodeId>,
}

/// Call-site resolution metadata of an emitted function/task: its model
/// index (for `CallFn` nodes) plus the signature pieces lowering needs.
#[derive(Clone)]
struct FuncMeta {
    ir: usize,
    is_task: bool,
    ret: Option<(u32, bool, bool, bool)>,
    ret_chandle: bool,
    ret_string: bool,
    formals: Vec<(NodeId, bool)>,
}

/// A `ref` formal bound at lowering to a whole module signal, so an event
/// control in the callee reads the actual's dependencies directly.
#[derive(Clone)]
struct StaticRef {
    formal: NodeId,
    lhs: IrLhs,
    read: IrExpr,
    dependencies: Vec<IrDependency>,
    const_ref: bool,
}

/// A native record `ref` formal bound at lowering to a module, static or
/// procedural-block record (or a constant member/index selection of one):
/// the specialization's body reads and writes the record's own leaves, so
/// writes publish and wake readers exactly as direct writes do (SIM-008).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct RecordRefBinding {
    formal: NodeId,
    /// Declaration owning the leaves, never another bound formal.
    root: NodeId,
    prefix: Vec<AggregatePathPart>,
    /// The formal has the column form and its actual is one image inside a
    /// column cell, which has no columns to hand over. The specialization
    /// takes the formal as a packed `ref` of that image, whatever selects
    /// the cell at the call; `root` and `prefix` carry nothing.
    cell: bool,
}

/// Identity of one subroutine specialization; see
/// [`Codegen::task_specializations`].
type SpecializationKey = (
    NodeId,
    NodeId,
    Vec<usize>,
    Vec<RecordRefBinding>,
    Vec<usize>,
);

/// Identity of one virtual family bound to records; see
/// [`Codegen::record_ref_families`].
type RecordRefPositions = Vec<(usize, NodeId, Vec<AggregatePathPart>, bool)>;
type RecordRefFamilyKey = (usize, RecordRefPositions, Vec<usize>);

/// Identity of a virtual-interface method's dispatch entry: descriptor,
/// method, record bindings and the formals that take their element's change
/// marker.
type RecordRefInterfaceKey = (usize, usize, RecordRefPositions, Vec<usize>);

/// A task specialization awaiting body lowering. `ir` indexes the model
/// entry cloned from the task's template definition.
struct PendingSpecialization {
    ir: usize,
    task: NodeId,
    inst: NodeId,
    statics: Vec<StaticRef>,
    records: Vec<RecordRefBinding>,
    /// Formals with a change marker (`IrFormal::record_marker`).
    watched: Vec<usize>,
}

/// How to read a formal argument (or local) in the lowered IR: width and
/// signedness of the storage (the read expression itself is carried by
/// [`FuncCtx::arg_ir`]).
#[derive(Clone)]
struct ArgMap {
    width: u32,
    signed: bool,
    two_state: bool,
}

#[derive(Clone)]
enum ChandleTarget {
    Object(usize),
    Local(String),
}

#[derive(Clone)]
enum ProcessTarget {
    Object(usize),
    Local(String),
}

/// Context for emitting a function/task definition body (or a specialization
/// that binds some `ref` formals to whole module signals): formals mapped to
/// their C expressions, locals to C locals, and the return variable.
#[derive(Clone, Default)]
struct FuncCtx {
    /// The Verilog function/task name.
    name: String,
    /// `true` for a task, `false` for a function (task calls are rejected
    /// inside function bodies).
    is_task: bool,
    /// Hidden class-object receiver for a method body. Ordinary functions
    /// and tasks leave this unset.
    class_receiver: Option<IrChandleExpr>,
    /// Return variable context; `None` for void functions and tasks.
    ret: Option<RetCtx>,
    /// io_decl arena node → C expression reading the formal.
    arg_read: HashMap<NodeId, ArgMap>,
    /// io_decl arena node → the IR expression reading the formal (mirrors
    /// `arg_read`; `FormalRead`/substituted bound arguments).
    arg_ir: HashMap<NodeId, IrExpr>,
    /// Event formal → the typed parameter naming its event object.
    event_args: HashMap<NodeId, IrEventRef>,
    /// io_decl arena node -> dependencies of a live actual binding. By-value
    /// inputs intentionally have no entry: their event expressions read the
    /// copied activation slot, not the caller's source after invocation.
    arg_dependencies: HashMap<NodeId, Vec<IrDependency>>,
    /// io_decl arena node → complete C address/lvalue expression for output
    /// and inout formals (`o0` for a C-function parameter, `&G_x` for static
    /// storage).
    arg_write: HashMap<NodeId, String>,
    /// Actual lvalues of `ref` formals a specialization binds statically.
    arg_lhs: HashMap<NodeId, Lhs>,
    /// Const-ref formals are readable but deliberately lack a writable
    /// binding so an attempted assignment is rejected during lowering.
    const_refs: HashSet<NodeId>,
    /// Canonical actual lvalues of const-ref formals a specialization binds.
    /// These are used only when rebinding the alias for a nested call; writes
    /// still consult `const_refs` and are rejected.
    const_ref_lhs: HashMap<NodeId, Lhs>,
    /// Static formal/local arena node → persistent model storage. Keeping
    /// this structural mapping lets validation and optimization see writes;
    /// `arg_write` alone is an opaque C address.
    persistent: HashMap<NodeId, SignalInfo>,
    /// Chandle formals/return variables remain native pointer values rather
    /// than being encoded as packed integers.
    chandle_read: HashMap<NodeId, IrChandleExpr>,
    chandle_write: HashMap<NodeId, ChandleTarget>,
    /// Process handles remain runtime-owned identities rather than packed
    /// values. Automatic locals use direct C locals; object-backed handles
    /// use the model object table.
    process_read: HashMap<NodeId, crate::sim::ir::IrProcessExpr>,
    process_write: HashMap<NodeId, ProcessTarget>,
    string_read: HashMap<NodeId, crate::sim::ir::IrStringExpr>,
    string_write: HashMap<NodeId, String>,
    /// Native address for a string binding, including const-ref aliases.
    /// `string_write` intentionally remains mutation-only.
    string_addr: HashMap<NodeId, String>,
    /// local var arena node → (C local name, width, signed, two-state).
    locals: HashMap<NodeId, (String, u32, bool, bool, bool)>,
    /// Arena node of the function-name return variable (when captured).
    ret_node: Option<NodeId>,
    /// Arena node of the separately emitted function/task definition, used
    /// when resolving lexical storage; disable targets are runtime activation
    /// identities.
    def_node: Option<NodeId>,
}

/// One entry of the control-flow scope stack while lowering statements:
/// either a named begin block (its runtime activation handles disable) or a
/// loop construct (`break`/`continue` jump to their labels). The `*_used`
/// flags keep unused labels out of the C output (`-Wall` warns on them).
enum CtrlScope {
    Block,
    Loop {
        brk: String,
        brk_used: bool,
        cont: String,
        cont_used: bool,
    },
    /// A randsequence statement: `break` outside a loop in one of its code
    /// blocks jumps to `exit` (IEEE 1800-2009 18.17.6).
    RandSequence {
        exit: String,
        exit_used: bool,
    },
}

struct EmitCtx<'c, 'a> {
    cg: &'c mut Codegen<'a>,
    path: String,
    saw_wait: bool,
    /// The bindings of the views that the target of the timed blocking
    /// assignment being lowered names, run again when its control has
    /// passed (`Codegen::target_interface_bindings`).
    target_rebinds: Vec<IrStmt>,
    /// The bindings of the views of its own that the target of the blocking
    /// assignment being split around a control (or around nothing) names
    /// through a computed handle (decision VM-D1): they run after the
    /// control, where the target is located, in the write's scope.
    placed_target_bindings: Vec<IrStmt>,
    /// The computed handles of the element target of the assignment being
    /// lowered, which it evaluates after its right-hand side (decision
    /// EO-D4, [`Codegen::source_before_target`]).
    late_target_receivers: Vec<IrStmt>,
    /// Exact process kind for the root process being lowered. Nested
    /// function/task contexts leave this unset; it distinguishes plain
    /// `always @*` from the SystemVerilog implicit-sensitivity forms.
    process_kind: Option<AlwaysKind>,
    /// Owning module-instance arena node (used to resolve unbound callees by
    /// name among the instance's function/task definitions).
    inst: NodeId,
    /// C expression for the recursion depth at a call site (`"0"` in
    /// processes, `"depth + 1"` in function bodies).
    depth_arg: String,
    /// Function/task body context while emitting a definition.
    func: Option<FuncCtx>,
    /// Fork-branch coroutines and monitor/strobe eval fns created while
    /// lowering this body, in encounter order (rendered ahead of the owning
    /// function/process).
    pre_fns: Vec<crate::sim::ir::IrPreFn>,
    /// Control-flow scope stack (named blocks = `disable` targets, loops =
    /// break/continue targets). Fresh per emitted C function (each process,
    /// function/task definition and fork branch starts its own context);
    /// with the sequential [`EmitCtx::label_seq`] this keeps every emitted
    /// label text unique within one C function.
    ctrl: Vec<CtrlScope>,
    label_seq: usize,
    /// `true` while lowering a `final begin … end` body (SV 1800-2005
    /// §10.7): timing controls (`#`/`@`/`wait`/fork suspension) are rejected.
    in_final: bool,
    /// What a call lowered with a captured argument frame belongs to, for
    /// diagnostics: a deferred assertion action or a sequence match item.
    call_owner: &'static str,
    /// Whether a method-call receiver that names static storage is read
    /// when the call runs rather than captured with the arguments: true for
    /// deferred assertion actions (decision S36-D3), false for sequence
    /// match items.
    late_receiver: bool,
    /// Replaces the `%m` scope of a hidden host process: the text plus the
    /// node whose named blocks extend it (`None` when no block can lie below).
    display_scope: Option<(String, Option<NodeId>)>,
    /// Label just before the `end` block-event samples of the subroutine
    /// being lowered (19.3): a `return` stores its value and jumps there,
    /// so leaving early still samples.
    coverage_end_exit: Option<String>,
    /// A `return` jumped to [`EmitCtx::coverage_end_exit`], so its label is
    /// emitted (an unused C label is a warning).
    coverage_end_exit_used: bool,
    /// Randsequence statements being lowered, innermost last.
    randseq: Vec<statements::RandseqState>,
}

/// Shape of an image-represented fixed array `with` operand.
struct FixedImageShape {
    bounds: (i32, i32),
    element_width: u32,
    /// Element state domain; meaningful when `two_state_runs` is empty.
    two_state: bool,
    /// `(lsb, width)` of each two-state run of an unpacked aggregate element
    /// whose members mix state domains. Empty when the element has one
    /// domain, so a packed element write applies the right conversion.
    two_state_runs: Vec<(u32, u32)>,
    /// Element default-uninitialized value for out-of-bounds source indices.
    fallback: IrConst,
}

/// Lowered LHS of an assignment.
#[derive(Clone)]
enum Lhs {
    Whole(SignalInfo),
    /// A complete C address/lvalue expression (a `sv4_t*` parameter such as
    /// `o0`, or `&_l0` for a local); no `&` is prepended by [`lhs_rhs_code`].
    WholeRef {
        addr: String,
        width: u32,
        signed: bool,
        two_state: bool,
        shortreal: bool,
    },
    /// A canonical reference-formal descriptor supplied by a caller.
    Ref {
        addr: String,
        width: u32,
        signed: bool,
        two_state: bool,
        const_ref: bool,
    },
    /// A fully lowered lvalue, such as the actual a specialization binds to a
    /// reference formal.  Keeping the typed IR here avoids
    /// rebuilding (or stringifying) selected lvalues during body lowering.
    Canonical(IrLhs),
    Bit(SignalInfo, IrExpr, bool),
    Part(SignalInfo, i128, i128, bool),
    IdxPart(SignalInfo, IrExpr, IrExpr, u32, bool, bool),
    /// A write to one array element, with an optional element-level
    /// bit/part-select.  Emitted as a guarded statement (out-of-range or
    /// unknown indices are no-ops), never as a plain `llg_ba` argument.
    ArrayElem(ArrayElemLhs),
    /// Streaming-concatenation assignment target and its unevaluated static
    /// slice size. The effective slice is clamped after the target width is
    /// known, matching expression streaming.
    Stream {
        parts: Vec<Lhs>,
        slice: Option<u128>,
        direction: IrStreamDirection,
    },
}

// ── Expression seam: IR lowering + rendering ──────────────────────────────────

fn enum_value_expr(value: Option<&Val>, name: &str) -> Result<IrExpr, String> {
    match value {
        Some(Val::Bits(bits)) => {
            let constant = val_to_const(bits)?;
            Ok(IrExpr::new(
                IrExprKind::Const(constant.clone()),
                constant.width,
                constant.signed,
                None,
            ))
        }
        Some(Val::Real(value)) => Ok(real_literal_expr(*value)),
        Some(Val::Str(_)) => Err(format!(
            "string enum constant `{name}` used as a value is not supported"
        )),
        None => Err(format!("enum constant `{name}` has no value")),
    }
}

// ── Lowering helpers ──────────────────────────────────────────────────────────

/// A real literal used as an expression (width 0, signed).
fn real_literal_expr(value: f64) -> IrExpr {
    IrExpr::new(
        IrExprKind::Const(IrConst {
            bits: vec![0],
            x: vec![0],
            z: vec![0],
            width: 0,
            signed: true,
            real: Some(value),
            fill: None,
        }),
        REAL_EXPR_WIDTH,
        true,
        None,
    )
}

/// A width-preserving bitwise negation (gate `not`/`nand`/`nor`/`xnor`).
fn bitneg_full_width(a: IrExpr) -> IrExpr {
    let w = a.width;
    let s = a.signed;
    IrExpr::new(
        IrExprKind::Un {
            op: IrUnOp::BitNeg,
            a: Box::new(a),
        },
        w,
        s,
        None,
    )
}

/// A constant with every bit set to 1 or 0 over `width` bits (pullup/
/// pulldown drivers).
fn const_bits_expr(width: u32, ones: bool) -> IrExpr {
    let nlimbs = (width as usize).div_ceil(64);
    let limb = if ones { u64::MAX } else { 0 };
    let mut bits = vec![limb; nlimbs];
    let tail = width as usize % 64;
    if tail != 0 && ones {
        bits[nlimbs - 1] = (1u64 << tail) - 1;
    }
    IrExpr::new(
        IrExprKind::Const(IrConst {
            bits,
            x: vec![0; nlimbs],
            z: vec![0; nlimbs],
            width,
            signed: false,
            real: None,
            fill: None,
        }),
        width,
        false,
        None,
    )
}

/// An all-Z constant over `width` bits (`sv4_mux`'s disabled branch of
/// enable gates).
fn const_z_expr(width: u32) -> IrExpr {
    let nlimbs = (width as usize).div_ceil(64);
    let mut z = vec![u64::MAX; nlimbs];
    let tail = width as usize % 64;
    if tail != 0 {
        z[nlimbs - 1] = (1u64 << tail) - 1;
    }
    IrExpr::new(
        IrExprKind::Const(IrConst {
            bits: vec![0; nlimbs],
            x: vec![0; nlimbs],
            z,
            width,
            signed: false,
            real: None,
            fill: None,
        }),
        width,
        false,
        None,
    )
}

/// An all-zero unsigned constant over `width` bits.
fn const_zero_expr(width: u32) -> IrExpr {
    let nlimbs = (width as usize).div_ceil(64);
    IrExpr::new(
        IrExprKind::Const(IrConst {
            bits: vec![0; nlimbs],
            x: vec![0; nlimbs],
            z: vec![0; nlimbs],
            width,
            signed: false,
            real: None,
            fill: None,
        }),
        width,
        false,
        None,
    )
}

/// An all-X constant over `width` bits. UDP input `x` matching treats runtime
/// Z as X explicitly in the evaluator, while unmatched rows return this value.
fn const_x_expr(width: u32) -> IrExpr {
    let nlimbs = (width as usize).div_ceil(64);
    let mut x = vec![u64::MAX; nlimbs];
    let tail = width as usize % 64;
    if tail != 0 {
        x[nlimbs - 1] = (1u64 << tail) - 1;
    }
    IrExpr::new(
        IrExprKind::Const(IrConst {
            bits: vec![0; nlimbs],
            x,
            z: vec![0; nlimbs],
            width,
            signed: false,
            real: None,
            fill: None,
        }),
        width,
        false,
        None,
    )
}

/// A signal read with the signal's own width/signedness.
fn sig_read_expr_full(info: &SignalInfo) -> IrExpr {
    let (width, signed) = if info.real {
        (0, false)
    } else {
        (info.width, info.signed)
    };
    IrExpr::new(IrExprKind::SigRead(info.ir), width, signed, None)
}

/// Packed assignment width, when it is statically known.  This is expression
/// context (LRM 11.6.1), not the final RHS-to-LHS conversion performed by the
/// emitter after expression evaluation.
fn packed_lhs_width(model: &IrModel, lhs: &IrLhs) -> Option<u32> {
    let width = match lhs {
        IrLhs::Whole(idx) => model.signal(*idx).ty.width(),
        IrLhs::PackedSelect { steps, .. } => steps.last().map_or(0, |step| step.width),
        IrLhs::TaggedSelect { steps, .. } => steps.last().map_or(0, |step| step.selection.width),
        IrLhs::WholeRef { width, .. } | IrLhs::Ref { width, .. } => *width,
        IrLhs::Bit(..) => 1,
        IrLhs::Part(_, left, right, _) => ((left - right).abs() + 1) as u32,
        IrLhs::IdxPart(_, _, _, width, _, _) => *width,
        IrLhs::ArrayElem { arr, elem_sel, .. } => match elem_sel {
            IrElemSel::Whole => model.array(*arr).elem_width,
            IrElemSel::Part(left, right) => ((left - right).abs() + 1) as u32,
            IrElemSel::Bit(_) => 1,
            IrElemSel::Indexed { width, .. } => *width,
            IrElemSel::PackedChain(steps) => steps.last().map_or(0, |step| step.width),
        },
        IrLhs::Stream { width, .. } => *width,
    };
    (width > 0).then_some(width)
}

fn apply_lhs_assignment_context(model: &IrModel, lhs: &IrLhs, rhs: IrExpr) -> IrExpr {
    if let IrLhs::Stream { width, .. } = lhs {
        // An unpack consumes the source's leftmost bits; extra low-order
        // bits are left unread (SV 11.4.14.3). A narrower source is a
        // frontend error, and the self-determined source is not widened.
        // A runtime-sized source records the maximum width; its own unpack
        // path checks and consumes the actual stream.
        if rhs.is_real() || rhs.width <= *width || rhs.width == LLG_MAX_WIDTH {
            return rhs;
        }
        let source_width = rhs.width;
        return IrExpr::new(
            IrExprKind::PartSel {
                base: Box::new(rhs),
                left: i64::from(source_width - 1),
                right: i64::from(source_width - width),
            },
            *width,
            false,
            None,
        );
    }
    if let Some(width) = packed_lhs_width(model, lhs) {
        apply_assignment_expression_width(rhs, width)
    } else {
        rhs
    }
}

/// Lower the arithmetic portion of a compound assignment or increment. The
/// target read is supplied by the mutation expression emitter; keeping this
/// helper independent of `StmtLower` lets expression-valued forms use exactly
/// the same width, signedness, real, and illegal-operation rules.
pub(super) fn lower_compound_expr_ir(
    path: &str,
    op: Operation,
    lhs: IrExpr,
    rhs: IrExpr,
) -> Result<IrExpr, String> {
    let real = lhs.is_real() || rhs.is_real();
    let result = match op {
        Operation::Add | Operation::Subtract | Operation::Multiply => {
            if real {
                let op = match op {
                    Operation::Add => IrRealBinOp::Add,
                    Operation::Subtract => IrRealBinOp::Sub,
                    _ => IrRealBinOp::Mul,
                };
                real_bin_expr(op, lhs, rhs)
            } else {
                let op = match op {
                    Operation::Add => IrBinOp::Add,
                    Operation::Subtract => IrBinOp::Sub,
                    _ => IrBinOp::Mul,
                };
                common_bin_expr(op, lhs, rhs)
            }
        }
        Operation::Divide | Operation::Modulo => {
            if real {
                real_bin_expr(
                    if op == Operation::Divide {
                        IrRealBinOp::Div
                    } else {
                        IrRealBinOp::Mod
                    },
                    lhs,
                    rhs,
                )
            } else {
                common_bin_expr(
                    if op == Operation::Divide {
                        IrBinOp::Div
                    } else {
                        IrBinOp::Mod
                    },
                    lhs,
                    rhs,
                )
            }
        }
        Operation::BitwiseAnd | Operation::BitwiseOr | Operation::BitwiseXor => {
            if real {
                return Err(format!(
                    "bitwise compound assignment on a real value in `{path}` is not supported"
                ));
            }
            common_bin_expr(
                match op {
                    Operation::BitwiseAnd => IrBinOp::BitAnd,
                    Operation::BitwiseOr => IrBinOp::BitOr,
                    _ => IrBinOp::BitXor,
                },
                lhs,
                rhs,
            )
        }
        Operation::ShiftLeft
        | Operation::ShiftRight
        | Operation::ArithmeticShiftLeft
        | Operation::ArithmeticShiftRight => {
            if real {
                return Err(format!(
                    "shift compound assignment on a real value in `{path}` is not supported"
                ));
            }
            let width = lhs.width;
            let signed = lhs.signed;
            IrExpr::new(
                IrExprKind::Bin {
                    op: match op {
                        Operation::ShiftLeft => IrBinOp::Shl,
                        Operation::ShiftRight => IrBinOp::Shr,
                        Operation::ArithmeticShiftLeft => IrBinOp::Ashl,
                        _ => IrBinOp::Ashr,
                    },
                    a: Box::new(lhs),
                    b: Box::new(rhs),
                },
                width,
                signed,
                None,
            )
        }
        other => {
            return Err(format!(
                "unsupported compound assignment operation {other:?} in `{path}`"
            ))
        }
    };
    Ok(result)
}

/// The nearest ancestor of each node that `accepts`, indexed by node. One table
/// instead of a walk over the parent links per query, which takes as many steps
/// as the node is deep.
fn nearest_ancestors(db: &Db, accepts: impl Fn(NodeId) -> bool) -> Vec<Option<NodeId>> {
    let mut nearest = vec![None; db.node_count()];
    let mut known = vec![false; nearest.len()];
    let mut path = Vec::new();
    for node in db.node_ids() {
        let mut current = node;
        let ancestor = loop {
            if known[current.index()] {
                break nearest[current.index()];
            }
            path.push(current);
            match db.node(current).parent {
                Some(parent) if !accepts(parent) => current = parent,
                ancestor => break ancestor,
            }
        };
        for node in path.drain(..) {
            nearest[node.index()] = ancestor;
            known[node.index()] = true;
        }
    }
    nearest
}

fn is_context_binary(op: IrBinOp) -> bool {
    matches!(
        op,
        IrBinOp::Add
            | IrBinOp::Sub
            | IrBinOp::Mul
            | IrBinOp::Div
            | IrBinOp::Mod
            | IrBinOp::BitAnd
            | IrBinOp::BitOr
            | IrBinOp::BitXor
            | IrBinOp::BitXNor
    )
}

/// Include a wider assignment LHS in context-determined expression width. The
/// expression's signedness still comes only from its operands; the LHS type
/// affects the later assignment conversion, not expression signedness.
fn apply_assignment_expression_width(expr: IrExpr, width: u32) -> IrExpr {
    if expr.is_real() || width < expr.width {
        return expr;
    }
    let signed = expr.signed;
    match expr.kind {
        IrExprKind::Bin { op, a, b } if is_context_binary(op) => IrExpr::new(
            IrExprKind::Bin {
                op,
                a: Box::new(expression_operand_with_context(*a, width, signed)),
                b: Box::new(expression_operand_with_context(*b, width, signed)),
            },
            width,
            signed,
            None,
        ),
        IrExprKind::Bin {
            op: op @ (IrBinOp::Pow | IrBinOp::Shl | IrBinOp::Shr | IrBinOp::Ashl | IrBinOp::Ashr),
            a,
            b,
        } => IrExpr::new(
            IrExprKind::Bin {
                op,
                a: Box::new(expression_operand_with_context(*a, width, signed)),
                b,
            },
            width,
            signed,
            None,
        ),
        IrExprKind::Mux { sel, a, b } => IrExpr::new(
            IrExprKind::Mux {
                sel,
                a: Box::new(expression_operand_with_context(*a, width, signed)),
                b: Box::new(expression_operand_with_context(*b, width, signed)),
            },
            width,
            signed,
            None,
        ),
        IrExprKind::Un {
            op: op @ (IrUnOp::Neg | IrUnOp::BitNeg),
            a,
        } => IrExpr::new(
            IrExprKind::Un {
                op,
                a: Box::new(expression_operand_with_context(*a, width, signed)),
            },
            width,
            signed,
            None,
        ),
        kind => IrExpr::new(kind, expr.width, expr.signed, expr.fill),
    }
}

/// Propagate a packed expression context into operators whose operands are
/// context-determined. Concatenation/replication operands, shift counts,
/// logical operands, and select indices deliberately remain self-determined.
fn expression_operand_with_context(expr: IrExpr, width: u32, signed: bool) -> IrExpr {
    match expr.kind {
        IrExprKind::Bin { op, a, b } if is_context_binary(op) => IrExpr::new(
            IrExprKind::Bin {
                op,
                a: Box::new(expression_operand_with_context(*a, width, signed)),
                b: Box::new(expression_operand_with_context(*b, width, signed)),
            },
            width,
            signed,
            None,
        ),
        IrExprKind::Bin {
            op: op @ (IrBinOp::Pow | IrBinOp::Shl | IrBinOp::Shr | IrBinOp::Ashl | IrBinOp::Ashr),
            a,
            b,
        } => IrExpr::new(
            IrExprKind::Bin {
                op,
                a: Box::new(expression_operand_with_context(*a, width, signed)),
                b,
            },
            width,
            signed,
            None,
        ),
        IrExprKind::Mux { sel, a, b } => IrExpr::new(
            IrExprKind::Mux {
                sel,
                a: Box::new(expression_operand_with_context(*a, width, signed)),
                b: Box::new(expression_operand_with_context(*b, width, signed)),
            },
            width,
            signed,
            None,
        ),
        IrExprKind::Un {
            op: op @ (IrUnOp::Neg | IrUnOp::BitNeg),
            a,
        } => IrExpr::new(
            IrExprKind::Un {
                op,
                a: Box::new(expression_operand_with_context(*a, width, signed)),
            },
            width,
            signed,
            None,
        ),
        kind => IrExpr::resize_to(
            IrExpr::new(kind, expr.width, expr.signed, expr.fill),
            width,
            signed,
        ),
    }
}

/// Apply packed operand context after checking the implementation width limit.
fn checked_operand_with_context(
    expr: IrExpr,
    width: u32,
    signed: bool,
    scope_path: &str,
    context: &str,
) -> Result<IrExpr, String> {
    if width > LLG_MAX_WIDTH {
        return Err(format!(
            "{context} width {width} exceeds maximum {LLG_MAX_WIDTH} in `{scope_path}`"
        ));
    }
    Ok(expression_operand_with_context(expr, width, signed))
}

fn wildcard_operand_with_context(
    expr: IrExpr,
    width: u32,
    signed: bool,
    scope_path: &str,
) -> Result<IrExpr, String> {
    checked_operand_with_context(
        expr,
        width,
        signed,
        scope_path,
        "wildcard comparison context",
    )
}

/// A context-determined packed arithmetic/bitwise node. Any unsigned operand
/// makes the common expression type unsigned; the runtime coerces both
/// operands to `max(w)` before applying the operation.
fn common_bin_expr(op: IrBinOp, a: IrExpr, b: IrExpr) -> IrExpr {
    let (w, s) = (a.width.max(b.width), a.signed && b.signed);
    IrExpr::new(
        IrExprKind::Bin {
            op,
            a: Box::new(a),
            b: Box::new(b),
        },
        w,
        s,
        None,
    )
}

/// A comparison/equality node after applying the common packed operand type.
/// Its result remains one-bit unsigned.
fn common_cmp_expr_ir(
    op: IrBinOp,
    a: IrExpr,
    b: IrExpr,
    scope_path: &str,
) -> Result<IrExpr, String> {
    if a.is_real() || b.is_real() {
        return Ok(cmp_expr_ir(op, a, b));
    }
    let width = a.width.max(b.width);
    let signed = a.signed && b.signed;
    Ok(cmp_expr_ir(
        op,
        checked_operand_with_context(a, width, signed, scope_path, "comparison context")?,
        checked_operand_with_context(b, width, signed, scope_path, "comparison context")?,
    ))
}

/// Internal binary node for already-shaped structural expressions.
fn bin_expr(op: IrBinOp, a: IrExpr, b: IrExpr) -> IrExpr {
    let (w, s) = (a.width.max(b.width), a.signed || b.signed);
    IrExpr::new(
        IrExprKind::Bin {
            op,
            a: Box::new(a),
            b: Box::new(b),
        },
        w,
        s,
        None,
    )
}

/// `===`/`!==` (`op`) of two real aggregate leaves: the operators compare
/// bit for bit (SV 11.4.5), so a real leaf compares its IEEE 754 bit pattern
/// and 0.0 differs from -0.0 (decision R05-D3). Equivalent aggregate types
/// pair a real leaf only with a real leaf.
fn real_leaf_case_cmp_ir(op: IrBinOp, a: IrExpr, b: IrExpr, path: &str) -> Result<IrExpr, String> {
    if !a.is_real() || !b.is_real() {
        return Err(format!(
            "case equality pairs a real aggregate member with an integral one in `{path}`"
        ));
    }
    let bits = |value: IrExpr| {
        IrExpr::new(
            IrExprKind::SysFunc(Box::new(IrSysFunc::RealToBits(Box::new(value)))),
            64,
            false,
            None,
        )
    };
    Ok(cmp_expr_ir(op, bits(a), bits(b)))
}

/// A comparison/equality node (1-bit unsigned result).
fn cmp_expr_ir(op: IrBinOp, a: IrExpr, b: IrExpr) -> IrExpr {
    IrExpr::new(
        IrExprKind::Bin {
            op,
            a: Box::new(a),
            b: Box::new(b),
        },
        1,
        false,
        None,
    )
}

/// The logical AND of `terms` as a balanced tree, keeping their left-to-right
/// order. `&&` over 0/1/X truths is associative, and the balanced form keeps
/// the IR depth logarithmic in the number of terms (a record with thousands
/// of leaves would otherwise nest thousands deep).
fn balanced_log_and(mut terms: Vec<IrExpr>) -> Option<IrExpr> {
    match terms.len() {
        0 => None,
        1 => terms.pop(),
        length => {
            let right = terms.split_off(length / 2);
            Some(cmp_expr_ir(
                IrBinOp::LogAnd,
                balanced_log_and(terms)?,
                balanced_log_and(right)?,
            ))
        }
    }
}

/// A unary reduction/logical node (result shape per the pre-IR emitter).
fn un_expr(op: IrUnOp, a: IrExpr) -> IrExpr {
    IrExpr::new(IrExprKind::Un { op, a: Box::new(a) }, 1, false, None)
}

fn real_bin_expr(op: IrRealBinOp, a: IrExpr, b: IrExpr) -> IrExpr {
    IrExpr::new(
        IrExprKind::RealBin {
            op,
            a: Box::new(a),
            b: Box::new(b),
        },
        REAL_EXPR_WIDTH,
        true,
        None,
    )
}

fn real_un_expr(a: IrExpr) -> IrExpr {
    IrExpr::new(
        IrExprKind::RealUn {
            op: IrRealUnOp::Neg,
            a: Box::new(a),
        },
        REAL_EXPR_WIDTH,
        true,
        None,
    )
}

fn lhs_integer_expr(value: i128) -> IrExpr {
    let signed = value < 0;
    let width: u32 = if (signed && value >= i128::from(i32::MIN))
        || (!signed && value <= i128::from(u32::MAX))
    {
        32
    } else if (signed && value >= i128::from(i64::MIN))
        || (!signed && value <= i128::from(u64::MAX))
    {
        64
    } else {
        128
    };
    let raw = value as u128;
    let mut bits = vec![raw as u64];
    if width == 128 {
        bits.push((raw >> 64) as u64);
    } else if width == 32 {
        bits[0] &= u64::from(u32::MAX);
    }
    IrExpr::new(
        IrExprKind::Const(IrConst {
            bits,
            x: vec![0; width.div_ceil(64) as usize],
            z: vec![0; width.div_ceil(64) as usize],
            width,
            signed,
            real: None,
            fill: None,
        }),
        width,
        signed,
        None,
    )
}

/// Reject malformed semantic operations before expression lowering indexes an
/// operand. Both runtime expression lowering and constant evaluation use this
/// boundary, so a partial frontend projection becomes a diagnostic rather
/// than a process panic.
fn validate_operation_arity(
    operation: Operation,
    actual: usize,
    context: &str,
) -> Result<(), String> {
    let Some(expected) = crate::sim::semantic::operation_arity_requirement(operation) else {
        return Ok(());
    };
    if actual < expected.0 || expected.1.is_some_and(|maximum| actual > maximum) {
        return Err(format!(
            "malformed {operation:?} operation in `{context}`: expected {} operands, got {actual}",
            expected.2
        ));
    }
    Ok(())
}

fn is_signed_based_literal(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.windows(3).any(|window| {
        window[0] == b'\''
            && window[1].eq_ignore_ascii_case(&b's')
            && matches!(window[2].to_ascii_lowercase(), b'b' | b'o' | b'd' | b'h')
    })
}

fn based_literal_width(text: &str) -> Option<u32> {
    let apostrophe = text.find('\'')?;
    let digits: String = text[..apostrophe]
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

fn fill_literal_token(text: &str) -> Option<u8> {
    let bytes = text.trim().as_bytes();
    if bytes.len() != 2 || bytes[0] != b'\'' {
        return None;
    }
    match bytes[1].to_ascii_lowercase() {
        b'0' => Some(0),
        b'1' => Some(1),
        b'x' => Some(2),
        b'z' => Some(3),
        _ => None,
    }
}

/// The IR form of a formal read; the backend spells the C shape (`a{idx}` or
/// `sv4_resize(*o{idx}, …)`) from the owning function's signature.
fn formal_read_expr(idx: usize, width: u32, signed: bool) -> IrExpr {
    IrExpr::new(IrExprKind::FormalRead(idx), width, signed, None)
}

/// Parse a depth-argument string (`"0"` or `"depth + 1"`) back into its
/// structured form.
fn parse_depth(s: &str) -> IrDepth {
    IrDepth {
        func_base: s == "depth + 1",
    }
}

/// IR form of `expr_to_vector`: convert a lowered value to an explicit
/// `(width, signed)` vector target — real payloads through `sv4_from_real`
/// through `sv4_from_real`, unsized fills through `sv4_fill`, everything else
/// through the source-signedness-aware resize chain.
fn ir_to_vector(e: IrExpr, width: u32, signed: bool) -> Result<IrExpr, String> {
    if e.is_real() {
        Ok(IrExpr::new(
            IrExprKind::CastToPacked { a: Box::new(e) },
            width,
            signed,
            None,
        ))
    } else {
        Ok(match e.fill {
            Some(fill) => IrExpr::new(IrExprKind::Fill(fill), width, signed, Some(fill)),
            None => ir_arg_resize(e, width, signed),
        })
    }
}

/// Convert to one packed storage type, including the X/Z-to-zero rule of
/// SystemVerilog two-state destinations.
fn ir_to_storage(e: IrExpr, width: u32, signed: bool, two_state: bool) -> Result<IrExpr, String> {
    if width == 0 {
        return e
            .is_real()
            .then_some(e)
            .ok_or_else(|| "real storage requires a real initializer".to_owned());
    }
    let converted = ir_to_vector(e, width, signed)?;
    Ok(if two_state {
        IrExpr::to_two_state(converted)
    } else {
        converted
    })
}

/// IR form of a value-preserving conversion to a formal/return shape
/// (`sv4_cast`; extension keyed off the source's signedness, LRM §6.24.1 /
/// §10.7).
fn ir_arg_resize(e: IrExpr, width: u32, signed: bool) -> IrExpr {
    IrExpr::convert_to(e, width, signed)
}

#[cfg(test)]
mod ir_mutation_tests;

#[cfg(test)]
mod operand_context_tests;

#[cfg(test)]
mod scaling_tests;

#[cfg(test)]
mod operation_arity_tests {
    use super::*;

    #[test]
    fn malformed_indexed_operations_are_rejected_before_lowering() {
        for (operation, operands) in [
            (Operation::Add, 0),
            (Operation::Add, 1),
            (Operation::Conditional, 2),
            (Operation::MultiConcat, 1),
        ] {
            let error = validate_operation_arity(operation, operands, "top.initial").unwrap_err();
            assert!(error.contains("malformed"));
            assert!(error.contains("top.initial"));
            assert!(error.contains(&format!("got {operands}")));
        }
    }

    #[test]
    fn legal_variable_and_fixed_operation_arities_are_accepted() {
        for (operation, operands) in [
            (Operation::UnaryMinus, 1),
            (Operation::Add, 2),
            (Operation::Conditional, 3),
            (Operation::Concat, 1),
            (Operation::MultiConcat, 2),
            (Operation::StreamLeftToRight, 2),
        ] {
            validate_operation_arity(operation, operands, "top.initial").unwrap();
        }
    }
}

#[cfg(test)]
mod semantic_string_tests {
    use super::*;

    #[test]
    fn native_string_bytes_are_not_escape_decoded_twice() {
        assert_eq!(
            decoded_string_bytes(&ValueData::Bytes(b"line\\n".to_vec())).unwrap(),
            b"line\\n"
        );
        assert_eq!(
            decoded_string_bytes(&ValueData::Str("line\\n".to_owned())).unwrap(),
            b"line\n"
        );
    }

    #[test]
    fn exact_string_values_keep_backslashes_through_value_decoding() {
        // A string parameter's exact bytes (for example an override such as
        // `-G MSG=a\b"c`) must not be escape-decoded a second time.
        let exact = b"a\\b\"c\\n\\101\n\x007\x7f\xff\xc3\xa9\xc3".to_vec();
        let Val::Str(text) = elab::decode_value_data(&ValueData::Bytes(exact.clone()), -1)
            .expect("UTF-8 string bytes")
        else {
            panic!("string bytes decode to a string value");
        };
        assert_eq!(decode_verilog_string(&text).unwrap(), exact);
        let Val::Str(text) = Val::from_string_bytes(&exact) else {
            panic!("string bytes decode to a string value");
        };
        assert_eq!(
            text,
            "a\\\\b\\\"c\\\\n\\\\101\\n\\0007\\177\\377\u{e9}\\303"
        );
        assert_eq!(decode_verilog_string(&text).unwrap(), exact);
    }

    #[test]
    fn display_format_accepts_native_string_bytes() {
        assert_eq!(
            decoded_string_text(&ValueData::Bytes(b"count=%0d".to_vec()), "$display format")
                .unwrap(),
            "count=%0d"
        );
    }
}

#[cfg(test)]
mod startup_spawn_tests {
    use super::*;

    #[test]
    fn startup_spawn_filter_work_scales_with_processes_and_finals() {
        for count in [32, 512] {
            let names = (0..count)
                .map(|index| format!("p_{index}"))
                .collect::<Vec<_>>();
            let finals = names.iter().step_by(2).cloned().collect::<Vec<_>>();
            let actions = HashSet::from([names[1].clone()]);
            let before = SPAWN_FILTER_WORK.with(std::cell::Cell::get);
            let spawns = startup_spawns(names.iter().map(String::as_str), &finals, &actions);
            let work = SPAWN_FILTER_WORK.with(std::cell::Cell::get) - before;
            assert_eq!(work, count * 2 + finals.len());
            assert_eq!(
                spawns,
                names.iter().skip(3).step_by(2).cloned().collect::<Vec<_>>()
            );
        }
    }

    /// Spawn labels of `source` lowered for `edition`, in startup order.
    fn startup_labels(source: &str, edition: crate::core::compile::LanguageEdition) -> Vec<String> {
        let result = crate::core::compile::compile_sources_checked(
            &[crate::core::compile::OwnedSource::compilation_unit(
                "startup_order.v",
                source,
            )],
            &crate::core::compile::CompileOpts {
                top: Some("tb".to_owned()),
                edition,
                ..Default::default()
            },
        )
        .expect("compile startup-order source");
        let db = Db::from_slang(&result.snapshot).expect("owned database");
        let lowered =
            lower_model(&db, &CodegenOptions::default()).expect("lower startup-order source");
        lowered
            .model
            .spawn_list()
            .into_iter()
            .map(|(_, label)| label.to_owned())
            .collect()
    }

    #[test]
    fn event_controlled_always_spawns_before_initializers_assignments_and_initials() {
        // Decision T0-D2: `always @(e) s` first, then the Verilog declaration
        // assignment, then every other process in emission order.
        let source = "module tb;\n\
                      reg v = 1'b0;\n\
                      wire w;\n\
                      initial $display(v);\n\
                      always begin @(v) $display(v); end\n\
                      assign w = v;\n\
                      always @(w) $display(w);\n\
                      endmodule\n";
        let labels = startup_labels(source, crate::core::compile::LanguageEdition::Verilog2001);
        assert_eq!(labels[0], "tb.always");
        assert!(labels[1].starts_with("tb.declaration_init."), "{labels:?}");
        assert_eq!(labels.len(), 5, "{labels:?}");
        assert_eq!(
            labels.iter().filter(|label| *label == "tb.always").count(),
            2
        );
        assert_eq!(
            labels.last().map(String::as_str),
            Some("tb.always"),
            "{labels:?}"
        );
        // SystemVerilog static initialization is no process (T0-D1).
        let labels = startup_labels(
            source,
            crate::core::compile::LanguageEdition::SystemVerilog2009,
        );
        assert_eq!(labels.len(), 4, "{labels:?}");
        assert_eq!(labels[0], "tb.always");
        assert_eq!(
            labels.last().map(String::as_str),
            Some("tb.always"),
            "{labels:?}"
        );
    }
}

#[cfg(test)]
mod name_chain_tests {
    use super::*;

    /// The stack every lowering here runs on.
    const STACK: usize = 64 << 20;
    /// The precision of a measured depth.
    const STEP: usize = 1 << 10;
    /// Less than any frame a walk spends on one call it follows.
    const MIN_LINK_BYTES: usize = 64;

    /// The database of a process that calls the first of `links` functions,
    /// each of which calls the next.
    fn chain(links: usize) -> Db {
        let chain: String = (0..links)
            .map(|link| {
                format!(
                    "function automatic int f{link}(int x); return f{}(x) + g; endfunction\n",
                    link + 1
                )
            })
            .collect();
        let source = format!(
            "module tb;\nint a, g, y;\n{chain}\
             function automatic int f{links}(int x); return x + g; endfunction\n\
             always_comb y = f0(a);\nendmodule\n"
        );
        let compiled = crate::core::compile::compile_sources_checked(
            &[crate::core::compile::OwnedSource::compilation_unit(
                "chain.sv", source,
            )],
            &crate::core::compile::CompileOpts {
                top: Some("tb".to_owned()),
                ..Default::default()
            },
        )
        .expect("compile the chain");
        Db::from_slang(&compiled.snapshot).expect("owned database")
    }

    /// Lower `db` on a stack whose floor lies `depth` bytes below its top.
    fn lower(db: &Db, depth: usize) -> Result<(), String> {
        crate::stack::run_on_stack(STACK, STACK - depth, || {
            lower_model(db, &CodegenOptions::default()).map(|_| ())
        })
        .expect("a thread")
    }

    /// The least depth, to a [`STEP`], at which `db` lowers, given that it
    /// lowers at `fits`. Frames differ between build profiles, so the test
    /// measures them rather than assuming a size.
    fn depth_needed(db: &Db, fits: usize) -> usize {
        let (mut refused, mut lowered) = (0, fits);
        while lowered - refused > STEP {
            let depth = refused + (lowered - refused) / 2;
            if lower(db, depth).is_ok() {
                lowered = depth;
            } else {
                refused = depth;
            }
        }
        lowered
    }

    /// A walk that follows calls is as deep as the chain of them, so it stops
    /// at the call that would leave too little stack for a nested tree.
    #[test]
    fn a_chain_of_calls_past_the_stack_is_a_located_error() {
        const LINKS: usize = 400;
        let long = chain(LINKS);
        let short = chain(1);
        let room = STACK - (1 << 20);
        lower(&long, room).expect("the chain fits");
        let long_depth = depth_needed(&long, room);
        let short_depth = depth_needed(&short, long_depth);
        assert!(
            long_depth >= short_depth + LINKS * MIN_LINK_BYTES,
            "each call the walk follows takes stack: {short_depth} bytes for one, \
             {long_depth} for {LINKS}"
        );
        // A floor between the two holds one call and not the chain.
        let depth = (short_depth + long_depth) / 2;
        lower(&short, depth).expect("one call fits");
        let error = lower(&long, depth).expect_err("the chain does not fit");
        assert!(error.contains(crate::stack::EXHAUSTED), "{error}");
        let error = CodegenError::new(error);
        assert!(
            error
                .location()
                .is_some_and(|location| location.starts_with("chain.sv:")),
            "{error:?}"
        );
    }
}

#[cfg(test)]
mod user_system_function_name_tests {
    use super::user_system_function_name;

    #[test]
    fn function_prototypes_name_their_system_function() {
        assert_eq!(
            user_system_function_name("function int $myf(input logic [7:0] v)"),
            Some("$myf")
        );
        assert_eq!(
            user_system_function_name("  function $f_2$x;"),
            Some("$f_2$x")
        );
        assert_eq!(user_system_function_name("task $t(int a)"), None);
        assert_eq!(user_system_function_name("functional $f"), None);
        assert_eq!(user_system_function_name("function int $(x)"), None);
    }
}
