//! ir — typed intermediate representation for the simulator model.
//!
//! Lowering from the semantic model ([`crate::sim::semantic`]) records every decision
//! once: widths, signedness, unsized-fill markers, sensitivity and read sets, timescale
//! scaling and C names. The backend renders these verbatim and the optimizer
//! ([`crate::sim::opt`]) never recomputes wake behavior.
//!
//! - an expression whose `width` is 0 is a *real* (double) value; packed values are
//!   never zero-width (`REAL_EXPR_WIDTH`);
//! - `fill: Option<u8>` marks a bare unsized fill literal (bit values 0/1/2=x/3=z),
//!   which conversions render as `sv4_fill` instead of `sv4_resize`;
//! - signal, array and function references index the [`IrModel`] tables, which are
//!   complete before any statement lowering runs;
//! - process order equals spawn order (comb, links, then always/initial); final blocks
//!   spawn into a post-simulation phase.

mod containers;
pub(in crate::sim) use containers::{
    fixed_array_capture_index, fixed_array_capture_name, shared_container_capture_name,
};
pub(in crate::sim) use native_values::{shared_native_capture_index, shared_native_capture_name};
mod checkers;
pub use checkers::IrFreeSet;
mod native_access;
pub use native_access::{IrClassAllocation, IrInterfacePart, IrNativeAccess, IrNativeAccessKind};
mod native_values;
pub(in crate::sim) use native_values::{
    fixed_cells, fixed_cells_count, is_class_handle_kind, native_item_count, native_leaf_type,
    validate_native_type,
};
pub use native_values::{IrNativeLeafExpr, IrNativeLeafValue, IrNativeValue};
mod objects;
mod patterns;
pub use patterns::{
    IrPattern, IrPatternClass, IrPatternEnumMember, IrPatternField, IrPatternMember,
    IrPatternPlace, IrPatternSource, IrPatternSpacing, IrPatternStorage, IrPatternType,
};
mod validate;
pub use containers::{
    IrAssocKey, IrAssocTraversal, IrBitStream, IrContainer, IrContainerElement, IrContainerExpr,
    IrContainerKind, IrContainerMember, IrContainerMethod, IrContainerReduction, IrContainerStmt,
    IrElementItem, IrElementItemValue, IrItemSelect, IrQueueBound, IrQueueSource, IrStreamSegment,
    IrStreamSelector, IrValueItemRoot, IrValueSlot, CLASS_KEY_WIDTH, NESTED_QUEUE_KIND,
    PROCESS_ELEMENT_KIND,
};
pub use objects::{
    IrArrayDimension, IrArrayQuery, IrArrayQueryKind, IrArrayQueryTarget, IrChandleExpr, IrClass,
    IrClassField, IrClassFieldType, IrDisplayArg, IrInterfaceBinding, IrInterfaceStorage,
    IrMailboxElement, IrMailboxExpr, IrMailboxTarget, IrMailboxValue, IrObject, IrObjectQuery,
    IrObjectStmt, IrObjectType, IrProcessControl, IrProcessExpr, IrProcessRandom, IrRunTimeFormat,
    IrStringExpr, IrStringInsideItem, IrSynchronization, IrVirtualInterface,
    IrVirtualInterfaceInstance, IrVirtualInterfaceMember, IrVirtualInterfaceMethod,
    IrVirtualInterfaceNested,
};

pub use validate::IrValidationError;
use validate::{CheckedModel, IrPath};

mod constants;
pub use constants::IrConst;
mod fixed_values;
pub use fixed_values::IrFixedValue;

mod fixed_array_cells;
pub(in crate::sim) use fixed_array_cells::FixedArrayCellShape;
pub use fixed_array_cells::{
    IrFixedArrayCells, IrFixedArrayOrder, IrFixedArrayOrderMethod, IrRealArrayOrder,
};
mod fixed_array_reductions;
pub use fixed_array_reductions::{IrFixedArrayReduction, IrFixedArrayReductionSource};
mod timing;
pub use timing::{
    expand_path_delays, IrModulePath, IrModulePathDestination, IrModulePathSet, IrPathCondition,
    IrPathEdge, IrPathLimits, IrPathPolarity, IrPathPulseOptions, IrPulseStyle, IrTimingCheck,
    IrTimingCheckKind, IrTimingCheckOptions, IrTimingCheckSet, IrTimingCondition, IrTimingEvent,
    IrTimingLine, IrTimingLineStorage, IrTimingPair, IrTimingTerminal, PATH_STYLE_ON_DETECT,
    PATH_STYLE_SHOW_CANCELLED, PATH_TRANSITIONS, TIMING_DISABLED, TIMING_EDGE_MASK,
    TIMING_EVENT_BASED, TIMING_REMAIN_ACTIVE,
};
mod switches;
pub use switches::{IrSwitch, IrSwitchControl, IrSwitchNetwork, IrSwitchNode};
mod sdf;
pub use sdf::{
    IrSdfAnnotation, IrSdfLoad, IrSdfOp, IrSdfTarget, SDF_INCREMENT, SDF_MIPD_SHIFT, SDF_PERCENT,
};
mod udp;
pub use udp::{
    IrUdpEdge, IrUdpInput, IrUdpNext, IrUdpOutput, IrUdpRow, IrUdpSequential, IrUdpSequentialRow,
    IrUdpTable,
};
mod expressions;
pub use expressions::{
    IrBinOp, IrBitQuery, IrDynamicCast, IrEnumMember, IrEnumMethod, IrEnumQuery, IrExpr,
    IrExprKind, IrFileInput, IrFileInputTarget, IrFileReadTarget, IrLeafMerge, IrMathFunc,
    IrMutationExpr, IrNativeBinding, IrPatternCheck, IrPatternExpr, IrPatternMatchKind,
    IrPlusArgTarget, IrPlusArgText, IrRandomFunc, IrRealBinOp, IrRealUnOp, IrRuntimeQuery,
    IrSampledCall, IrSampledClock, IrSampledClockKind, IrSampledDomain, IrSampledFunc, IrScanScope,
    IrSequenceExpr, IrSysFunc, IrTaggedMemberGuard, IrTaggedSelectStep, IrTimeKind, IrUnOp,
};
mod lvalues;
pub use lvalues::{
    IrElemSel, IrInsideArray, IrInsideArrayElement, IrInsideItem, IrLhs, IrPackedSelect,
    IrStreamDirection, IrStreamTarget,
};
mod calls;
pub(in crate::sim) use calls::call_argument_name;
pub use calls::{
    with_index_check_hint, IrCall, IrCallArg, IrCallExpr, IrDepth, IrElementRef, IrElementRefKind,
    IrElementRoot, IrElementStep, IrLeafTarget, IrRefCompanion, IrRefStop, IrVirtualCall,
    HINT_SEPARATOR, INDEX_CHECK_HINT, UNSELECTED_REF_BIND_MESSAGE, UNSELECTED_REF_MESSAGE,
};
mod coverage;
pub(in crate::sim) use coverage::FSM_MAX_STATE_BITS;
pub use coverage::{
    IrAssertionCoverage, IrAssertionItem, IrAssertionItemForm, IrAssertionItemKind,
    IrCoverageApiCall, IrCoverageApiFunction, IrCoverageInstance, IrCoverageScope, IrFsm,
    IrFsmExpression, IrFsmPart, IrFsmState, IrStatementItem, IrToggleSignal,
};
pub use coverage::{
    IrCoverAutomatic, IrCoverBin, IrCoverBinKind, IrCoverBinShape, IrCoverBound, IrCoverCount,
    IrCoverCross, IrCoverCrossBin, IrCoverItem, IrCoverRepeat, IrCoverSelect, IrCoverTransBin,
    IrCoverTransSet, IrCoverTransStep, IrCoverTransitions, IrCoverWide, IrCoverageCrossSample,
    IrCoverageOption, IrCoverageQuery, IrCoverageSample, IrCoverageStmt, IrCoverageText,
    IrCoverageTextQuery, IrCoverageType, IrCoverageTypeItem, IrCoverageTypeOption, IrCovergroup,
    IrCoverpoint,
};
mod randomize;
pub use randomize::{
    rand_cyclic_state_width, IrRandArray, IrRandArrayKind, IrRandBlock, IrRandCall, IrRandDist,
    IrRandDistItem, IrRandLeaf, IrRandNode, IrRandOp, IrRandOrder, IrRandProblem, IrRandQuery,
    IrRandSite, IrRandSlot, IrRandStmt, IrRandUnit, IrRandVar, RAND_CYCLIC_MAX_WIDTH, RAND_NONE,
    RAND_ORDER_ARRAY, RAND_ORDER_ELEM, RAND_ORDER_SIZE, RAND_RANGE_LOOP, RAND_SLOT_ARRAY,
    RAND_STEP_FAILED, RAND_STEP_NEED_CALLS, RAND_STEP_OK,
};
mod statements;
pub use statements::{
    IrActivationTarget, IrCaseItem, IrCaseKind, IrClockingSampleMode, IrDisplayRadix, IrFileOp,
    IrInertialEnable, IrJumpState, IrJumpStateOp, IrMemoryAccess, IrMemoryAddressingPolicy,
    IrMemoryImage, IrMemoryRadix, IrMemorySelector, IrMemorySelectorKind, IrMemoryStorage,
    IrMemoryView, IrStmt, IrStochasticStmt, IrUniquePriorityCheck, IrWaveDumpVars, IrWaveScopes,
    IrWaveStorage, IrWaveVariable,
};
mod events;
pub use events::{
    IrCapture, IrCapturedBranch, IrDeferredAction, IrDelay, IrEdge, IrEvent, IrEventCapture,
    IrEventContext, IrEventRef, IrInertialDelay, IrJoinKind, IrRuntimeTransitionDelay,
    IrTransitionDelay, IrWaitSrc,
};
mod assertions;
pub use assertions::{
    IrAssertion, IrAssertionControlKind, IrAssertionEndpoint, IrAssertionFuture,
    IrConcurrentAssertionKind, IrImmediateAssertionKind, IrProperty, IrPropertyBinaryOp,
    IrPropertyClock, IrPropertyNode, IrSequence, IrSequenceJoin, IrSequenceJoinKind,
    IrSequenceLocal, IrSequenceRange, IrSequenceTransition, IrSeverityLevel, IrSeverityOrigin,
};
mod processes;
pub(in crate::sim) use processes::{continuous_writes, lhs_signals};
pub use processes::{
    IrContinuousDriver, IrPreFn, IrProcess, IrProcessKind, IrRedrive, IrRedriveAction,
    IrRedriveTarget, IrShape,
};
mod functions;
pub(in crate::sim) use functions::{
    dimension_size, CALLBACK_CALL_DEPTH, CALLBACK_INLINED_CALLS, RAND_FEED_SITE,
    RAND_FEED_SITE_PARAM, RAND_FEED_STATUS, RAND_FEED_STATUS_PARAM,
};
mod callback_inline;
pub(in crate::sim) use callback_inline::{
    callback_argument_values, callback_body, callback_call_blocker, callback_safe_statements,
    lhs_signal, private_callback_target, CallbackBlocker, CallbackEffect,
};
mod virtual_dispatch;
pub use functions::{
    IrCallerFrame, IrDpiExport, IrDpiImport, IrDpiType, IrFormal, IrFormalMode, IrFunc, IrLocal,
    IrVpiAutoStorage, IrVpiAutomatic,
};
pub(in crate::sim) use virtual_dispatch::VirtualDispatch;
mod initialization;
pub use initialization::{IrInitPhase, IrInitStep, IrInitTarget, IrInitialization};
mod storage;
pub(in crate::sim) use storage::{constant_cell, IrCellNames};
pub use storage::{
    IrArray, IrNetAliasBinding, IrNetArray, IrNetCellRun, IrNetGroup, IrNetKind, IrSignal,
};
mod vpi;
pub use vpi::{
    IrVpiArgRef, IrVpiBuiltinCall, IrVpiCode, IrVpiCompileArg, IrVpiCompileCall, IrVpiConn,
    IrVpiConnRole, IrVpiConstant, IrVpiContainer, IrVpiDirection, IrVpiImport, IrVpiInstance,
    IrVpiObject, IrVpiObjectKind, IrVpiQualifiers, IrVpiTiming, IrVpiTypespec, IrVpiTypespecKind,
    IrVpiTypespecMember, IrVpiUdp, IrVpiVarKind,
};
mod vpi_dynamic;
pub use vpi_dynamic::{
    IrVpiArrayType, IrVpiBuiltin, IrVpiClass, IrVpiClassItem, IrVpiClassItemKind, IrVpiDynamic,
    IrVpiField, IrVpiKey, IrVpiRand, IrVpiShape, IrVpiStatic, IrVpiStorage, IrVpiVisibility,
};

/// Upper bound on one generated `llg_net_t`'s driver count. The runtime stores
/// the count in a C `int`; this is a representation limit checked before
/// emission, not an admission ceiling on legal net connectivity.
pub const LLG_MAX_NET_DRIVERS: usize = i32::MAX as usize;
/// Maximum number of arguments exposed through one generated VPI call.
pub const LLG_MAX_VPI_ARGS: usize = 256;
/// Maximum number of cells in one generated fixed unpacked array.
///
/// Large integral variable arrays use lazy stable cells and an owned default,
/// allocated only as cells are written (`rt/scheduler/fixed_arrays.c`), as do
/// large arrays of value elements (`rt/container/value_cells.c`), and both
/// index cells in 64 bits. The bound keeps the bit count of a whole array
/// (cells times an element below 2^20 bits) within 64 bits; the frontend's
/// object size limit (2^34 bits) is lower. It is a generated-model
/// representation ceiling, not a language or packed-value width limit.
/// Lowering and IR validation check the dimension product before cell tables
/// or C declarations are created.
pub const LLG_MAX_FIXED_ARRAY_CELLS: u64 = 1 << 44;

/// Most cells of a fixed array of packed or real cells whose storage is
/// allocated whole when the model starts, which has no lazy form: real-valued
/// and net arrays, and fixed-array members of records stored in columns.
pub const LLG_MAX_EAGER_ARRAY_CELLS: u64 = 1 << 24;

/// Most elements of a fixed array (or row) that an array manipulation
/// method other than a reduction takes: `sort`, `rsort`, `reverse` and
/// `shuffle` visit every element, and the locator methods (`find*`, `min`,
/// `max`, `unique*`) copy them all into a queue first, so their time and,
/// except for `reverse`, memory grow with the declared size rather than
/// with the cells written. The reductions fold runs of equal cells and have
/// no such limit.
pub const LLG_MAX_ARRAY_METHOD_CELLS: u64 = 1 << 24;

/// Most cells of a fixed array registered for waveform dumps. A dumped array
/// registers, and so materializes, every cell when the model starts; a
/// larger one is left out of the dump with a warning (memories are not dumped
/// by the text, IEEE 1800-2009 21.7.2.1), and naming it in `$dumpvars` is an
/// error.
pub const LLG_MAX_WAVE_ARRAY_CELLS: u64 = 1 << 24;

/// Fixed arrays above this count store their cells on use, in lazy, stable
/// cell storage: integral variable arrays (`rt/scheduler/fixed_arrays.c`),
/// fixed arrays nested in values (`LLG_VALUE_FIXED_CELLS`,
/// [`fixed_cells`]) and fixed arrays of named events, which
/// become containers of event elements (`rt/container/value_cells.c`).
pub const LLG_DENSE_FIXED_ARRAY_CELLS: u64 = 4096;

/// Most cells of an array whose nonblocking element updates go to a static
/// table of shadows, 48 bytes per cell on 64-bit targets
/// (`codegen/lowering/statements/nba_shadows.rs`); a larger array keeps a
/// queued record per update. See `docs/sim_performance_tradeoffs.md` for the
/// census behind it.
pub const LLG_NBA_ELEMENT_SHADOW_MAX_CELLS: u64 = 256;

/// Fewest cells of a record member array that the design's selections may turn
/// into one descriptor column below [`LLG_DENSE_FIXED_ARRAY_CELLS`]
/// (`codegen/lowering/collection/record_columns/choice.rs`). See
/// `docs/sim_performance_tradeoffs.md` for the measurement behind it.
pub const LLG_RECORD_COLUMN_MIN_CELLS: u64 = 16;

/// Fewest consecutive fixed-array cells that a whole-value read or write accesses
/// with one runtime range call instead of one access per element (emitter
/// `owned/dense_cells.rs`); lowering captures whole-array sources of at least
/// this many cells as one image so their element stores form such a run.
/// See `docs/sim_performance_tradeoffs.md` for the measurement behind it.
pub const LLG_DENSE_CELL_RUN_MIN: usize = 6;

/// Largest weight of one run of consecutive statements that the emitter outlines into
/// its own C function (`emit_c/owned/outline.rs`), and the sequence weight from which it
/// starts; lighter bodies are emitted unchanged. The weight counts IR statements, lvalues
/// and expression nodes plus the fixed C of formatting arguments and block scopes.
/// Compile time is superlinear in function size, so each function's share is bounded.
/// See `docs/sim_performance_tradeoffs.md`.
pub const LLG_OUTLINE_RUN_WEIGHT: usize = 1024;

/// Smallest weight of an outlined run: a shorter run stays inline, where it
/// costs no call. See [`LLG_OUTLINE_RUN_WEIGHT`].
pub const LLG_OUTLINE_MIN_RUN_WEIGHT: usize = 128;

fn validate_width(path: &str, width: u32) -> Result<(), IrValidationError> {
    if width != 0 {
        Ok(())
    } else {
        Err(IrValidationError::new(path, "packed width must be nonzero"))
    }
}

/// A lowered storage type.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum IrType {
    /// A packed 4-state vector (`sv4_t`).
    Packed {
        width: u32,
        signed: bool,
        two_state: bool,
    },
    /// A real scalar stored in a companion `double` global.
    Real {
        /// `true` for `shortreal` (values round through C `float`).
        shortreal: bool,
    },
}

/// Stable identity for one activation frame.
///
/// A frame id is assigned while lowering a fork capture site.  It is kept
/// separate from generated C names so later passes can reason about storage
/// ownership without treating an emitter spelling as an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FrameId(u32);

impl FrameId {
    pub const fn new(index: u32) -> Self {
        Self(index)
    }

    pub const fn index(self) -> u32 {
        self.0
    }
}

/// Lifetime class of a typed storage descriptor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StorageLifetime {
    /// One model-wide/static declaration.
    Static,
    /// One invocation or lexical block activation.
    Automatic,
}

/// Ownership mode of a typed storage descriptor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StorageOwnership {
    /// The owner is an enclosing activation and must outlive this use.
    Borrowed,
    /// This frame owns a cloned value until the capture completes.
    Owned,
    /// Multiple child activations retain one shared frame.
    Shared,
}

/// Value representation carried by an activation slot.
///
/// This is deliberately independent of [`IrType`]: a storage descriptor
/// identifies ownership and lifetime, while the expression type identifies
/// how a value is evaluated.  Keeping the two separate lets retained frames
/// grow to strings/aggregates without making a C pointer the storage ABI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StorageKind {
    /// Four-state packed storage (`sv4_t`).
    Packed,
    /// IEEE real/shortreal storage (`double` in the runtime frame).
    Real,
    /// A runtime-owned object handle copied into an activation frame.  The
    /// handle itself remains owned by the runtime object registry; frames do
    /// not retain host pointers or attempt to clone/drop the object.
    Opaque,
    /// A named-event handle: a borrowed parent handle or copied object identity.
    Event,
    /// An owned string value (`llg_string_t`), or a shared frame's string.
    String,
    /// An activation container in a shared frame's object slot.
    Container,
    /// An activation native value (`llg_native_root_t`) in slot 0 of a shared
    /// frame whose later slots hold its companion containers.
    Native,
    /// An activation fixed-size unpacked array kept as array storage
    /// (`llg_fixed_array_t`, or `double` cells for a real array), borrowed by
    /// a feed lowered in its caller's scope ([`IrCallerFrame`]).
    Array,
}

/// A typed reference to one slot in an activation frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StorageRef {
    frame: FrameId,
    slot: u32,
    declaration: u32,
    lifetime: StorageLifetime,
    ownership: StorageOwnership,
    kind: StorageKind,
}

impl StorageRef {
    pub const fn new(
        frame: FrameId,
        slot: u32,
        lifetime: StorageLifetime,
        ownership: StorageOwnership,
    ) -> Self {
        Self {
            frame,
            slot,
            declaration: u32::MAX,
            lifetime,
            ownership,
            kind: StorageKind::Packed,
        }
    }

    pub const fn for_declaration(
        frame: FrameId,
        slot: u32,
        declaration: u32,
        lifetime: StorageLifetime,
        ownership: StorageOwnership,
    ) -> Self {
        Self {
            frame,
            slot,
            declaration,
            lifetime,
            ownership,
            kind: StorageKind::Packed,
        }
    }

    pub const fn frame(self) -> FrameId {
        self.frame
    }

    pub const fn slot(self) -> u32 {
        self.slot
    }

    pub const fn declaration(self) -> Option<u32> {
        if self.declaration == u32::MAX {
            None
        } else {
            Some(self.declaration)
        }
    }

    pub const fn lifetime(self) -> StorageLifetime {
        self.lifetime
    }

    pub const fn ownership(self) -> StorageOwnership {
        self.ownership
    }

    pub const fn kind(self) -> StorageKind {
        self.kind
    }

    pub const fn with_kind(mut self, kind: StorageKind) -> Self {
        self.kind = kind;
        self
    }
}

/// A stable storage dependency used by sensitivity-driven processes and waits.
///
/// Dependency keys identify storage rather than transient addresses.  In
/// particular, resizable containers use their contents/shape keys instead of
/// retaining pointers into allocations that a resize or delete may replace.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum IrDependency {
    /// Static bit interval within a packed scalar or fixed-array element.
    PackedRange {
        storage: Box<IrDependency>,
        lsb: u32,
        width: u32,
    },
    /// A scalar packed value (the string is the generated C storage name).
    Scalar(String),
    /// A scalar real/shortreal value (the string is the generated C storage
    /// name). Real storage is kept distinct from packed `sv4_t` storage so
    /// wait and sensitivity lowering cannot accidentally use vector helpers.
    Real(String),
    /// One element of a fixed unpacked array, in flattened storage order.
    ArrayElement { array: usize, index: u64 },
    /// Any value in a fixed unpacked array.
    ArrayContents(usize),
    /// A value in a dynamic/queue/associative container.
    ContainerContents(usize),
    /// Container membership/size/shape (including insertion/deletion).
    ContainerShape(usize),
    /// A persistent native string object. The generated model gives each
    /// string object a stable packed change marker used by link processes.
    Object(usize),
    /// The fork-shared activation cell bound to the waiting process's local
    /// `local` (packed, or real when `real`). Sharing processes write it
    /// through publishing stores, so its address is a wait source.
    SharedCell { local: String, real: bool },
    /// The change marker of the fork-shared string (or, when `handle`, the
    /// handle) the waiting process names `local`: a string carries the
    /// marker its frame owns; a handle's frame slot keeps it beside the
    /// handle (`llg_frame_opaque_marker`).
    SharedNative { local: String, handle: bool },
    /// The storage behind `ref` formal `index` of the enclosing typed subroutine, named at
    /// run time through its descriptor (a real `ref` formal is the cell address itself).
    /// A packed descriptor may name several storages, so only dependency waits, which
    /// expand it when they arm, use it; plain and edge controls use
    /// [`IrWaitSrc::RefFormal`].
    RefFormal { index: usize, real: bool },
    /// The change marker of the string (or, when `handle`, the class
    /// handle variable) that string or handle `ref` formal `index` of the
    /// enclosing typed subroutine names at run time. Storage without a
    /// marker selects one that never changes.
    NativeRefFormal { index: usize, handle: bool },
    /// The packed or real storage that native access `name`
    /// ([`crate::sim::ir::IrNativeAccess`]) selects when the wait arms; for a class handle
    /// property, the marker its object toggles when the property is rebound. Only waits
    /// that arm again after every wake (`WaitAny`, `WaitCond`, sensitivity loops) may name
    /// it, so rebinding the receiver moves the next wait; a null or invalid receiver
    /// selects storage that never changes.
    NativeAccess(String),
    /// The contents marker of model-lifetime native value `.0` (a static
    /// subroutine record with string, real, handle or container members,
    /// [`IrNativeValue::marker`]): one toggle says that some store changed
    /// the value, so only consumers that evaluate what they read again may
    /// name it (level waits, process-evaluated event plans, sensitivity
    /// loops and reports).
    NativeValue(usize),
}

impl IrDependency {
    pub fn scalar(name: impl Into<String>) -> Self {
        Self::Scalar(name.into())
    }

    pub fn real(name: impl Into<String>) -> Self {
        Self::Real(name.into())
    }

    pub fn object(index: usize) -> Self {
        Self::Object(index)
    }

    pub fn scalar_name(&self) -> Option<&str> {
        match self {
            Self::Scalar(name) => Some(name),
            Self::PackedRange { storage, .. } => storage.scalar_name(),
            _ => None,
        }
    }

    pub fn real_name(&self) -> Option<&str> {
        match self {
            Self::Real(name) => Some(name),
            _ => None,
        }
    }
}

impl From<String> for IrDependency {
    fn from(value: String) -> Self {
        Self::Scalar(value)
    }
}

impl From<&str> for IrDependency {
    fn from(value: &str) -> Self {
        Self::Scalar(value.to_owned())
    }
}

impl IrType {
    /// Construct a packed type with a nonzero width, independent of backends.
    pub fn packed(width: u32, signed: bool) -> Result<Self, IrValidationError> {
        validate_width("type.width", width)?;
        Ok(Self::Packed {
            width,
            signed,
            two_state: false,
        })
    }

    /// Packed width, or 0 for real types.
    pub fn width(&self) -> u32 {
        match self {
            IrType::Packed { width, .. } => *width,
            IrType::Real { .. } => 0,
        }
    }

    pub fn signed(&self) -> bool {
        match self {
            IrType::Packed { signed, .. } => *signed,
            IrType::Real { .. } => false,
        }
    }

    /// Whether packed storage coerces X/Z to zero.
    pub fn two_state(&self) -> bool {
        matches!(
            self,
            Self::Packed {
                two_state: true,
                ..
            }
        )
    }
}

/// Waveform dumping the driver requested without `$dumpfile`/`$dumpvars`.
///
/// Startup opens `file` and selects `selection` at time zero; the design's own
/// `$dumpfile` and `$dumpvars` calls are then ignored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrWaveStart {
    pub(in crate::sim) file: String,
    pub(in crate::sim) selection: IrWaveDumpVars,
}

impl IrWaveStart {
    pub fn new(file: String, selection: IrWaveDumpVars) -> Self {
        Self { file, selection }
    }

    pub fn file(&self) -> &str {
        &self.file
    }

    pub fn selection(&self) -> &IrWaveDumpVars {
        &self.selection
    }
}

/// Typed operation staging used while building an executable model.
///
/// [`crate::sim::execution::ExecutionModel::lower`] moves process bodies into
/// executable blocks. Optimization and whole-model emission do not accept this
/// staging representation directly.
#[derive(Clone, Debug)]
pub struct IrModel {
    pub(in crate::sim) design_name: String,
    /// Design time precision in fs (scheduler tick unit).
    pub(in crate::sim) precision_fs: u64,
    /// At least one waveform-control system task was lowered, or the driver
    /// requested dumping.
    pub(in crate::sim) waveform: bool,
    /// Driver-requested dumping that starts at time zero.
    pub(in crate::sim) wave_start: Option<IrWaveStart>,
    /// Every change of a dumped variable is its own record (`--wave-deltas`,
    /// decision S47-D15); meaningful only with `waveform`.
    pub(in crate::sim) wave_deltas: bool,
    /// Static block and subroutine variables and events the waveform dumps;
    /// empty unless `waveform`.
    pub(in crate::sim) wave_variables: Vec<IrWaveVariable>,
    pub(in crate::sim) signals: Vec<IrSignal>,
    pub(in crate::sim) net_groups: Vec<IrNetGroup>,
    pub(in crate::sim) arrays: Vec<IrArray>,
    pub(in crate::sim) containers: Vec<IrContainer>,
    pub(in crate::sim) objects: Vec<IrObject>,
    /// Nominal class layouts used by class handles and method receivers.
    pub(in crate::sim) classes: Vec<IrClass>,
    /// Typed dynamic member lvalues, resolved at each use rather than C fragments.
    pub(in crate::sim) native_accesses: Vec<IrNativeAccess>,
    /// Recursive types of descriptor-backed native values, emitted once each.
    pub(in crate::sim) native_types: Vec<IrContainerElement>,
    /// Descriptor-backed native aggregate storage (formals, results, locals).
    pub(in crate::sim) native_values: Vec<IrNativeValue>,
    /// Display types of `%p` arguments, children before parents.
    pub(in crate::sim) pattern_types: Vec<IrPatternType>,
    /// Display layout of every class, indexed like `classes`; empty when no
    /// `%p` argument can reach a class object.
    pub(in crate::sim) pattern_classes: Vec<IrPatternClass>,
    pub(in crate::sim) class_allocations: Vec<IrClassAllocation>,
    /// Virtual-interface descriptors and their concrete instance bindings.
    pub(in crate::sim) virtual_interfaces: Vec<IrVirtualInterface>,
    /// User-defined primitive definitions, shared across gate instances.
    pub(in crate::sim) udp_tables: Vec<IrUdpTable>,
    /// Sequential UDP instance states: the `udp_tables` index of each
    /// instance's definition. Each entry is one persistent state record that
    /// only that instance's [`IrStmt::UdpStep`] updates.
    pub(in crate::sim) udp_states: Vec<usize>,
    /// Simple module paths, one set per module instance that declares any
    /// (IEEE 1800-2009 30.4). Empty for designs without specify paths.
    pub(in crate::sim) module_paths: Vec<IrModulePathSet>,
    /// Bidirectional pass switches (IEEE 1800-2009 28.8); empty for designs
    /// without them.
    pub(in crate::sim) switch_network: IrSwitchNetwork,
    /// Global pulse controls of every module path (30.7.2, 30.7.4).
    pub(in crate::sim) path_pulse: IrPathPulseOptions,
    /// System timing checks, one set per module instance that declares any
    /// (IEEE 1800-2009 31). Empty for designs without timing checks.
    pub(in crate::sim) timing_checks: Vec<IrTimingCheckSet>,
    /// Global timing check controls.
    pub(in crate::sim) timing_check_options: IrTimingCheckOptions,
    /// The hidden one-bit two-state signal the runtime toggles to wake the
    /// timing process; present exactly when `timing_checks` is not empty.
    pub(in crate::sim) timing_doorbell: Option<usize>,
    /// SDF annotations (IEEE 1800-2009 32), applied by
    /// [`IrStmt::SdfAnnotate`] or, listed in `sdf_startup`, before
    /// simulation starts. Empty without `$sdf_annotate` and `--sdf`.
    pub(in crate::sim) sdf_annotations: Vec<IrSdfAnnotation>,
    pub(in crate::sim) sdf_startup: Vec<u32>,
    /// The writable rise, fall and turn-off delays of each gate an SDF
    /// annotation targets, initialized with the gate's own delays.
    pub(in crate::sim) sdf_gate_delays: Vec<IrTransitionDelay>,
    /// The load port bits SDF interconnect delays annotate.
    pub(in crate::sim) sdf_loads: Vec<IrSdfLoad>,
    pub(in crate::sim) events: Vec<IrEvent>,
    pub(in crate::sim) funcs: Vec<IrFunc>,
    /// Concurrent assertion instances, kept outside ordinary process IR.
    pub(in crate::sim) assertions: Vec<IrAssertion>,
    /// Sampled-value clocks and the expression histories sampled on them.
    pub(in crate::sim) sampled_clocks: Vec<IrSampledClock>,
    pub(in crate::sim) sampled_domains: Vec<IrSampledDomain>,
    /// Comb drivers, then links, then always/initial processes — push order
    /// equals spawn order.
    pub(in crate::sim) processes: Vec<IrProcess>,
    /// The continuous drivers a release repeats in place (IEEE 1800-2009
    /// 10.6.2); empty for a model that can execute no release of a
    /// continuously driven variable.
    pub(in crate::sim) redrives: Vec<IrRedrive>,
    pub(in crate::sim) init_steps: Vec<IrInitStep>,
    /// Spawned function names in spawn order (labels resolve through
    /// `processes`).  Final-block processes are NOT in this list; they run
    /// after the scheduler exits (see `final_spawns`).
    pub(in crate::sim) spawns: Vec<String>,
    /// Final-block process function names (`final begin … end`, SV
    /// 1800-2005 §10.7) in spawn order.  The backend registers them via
    /// `llg_spawn_final` and runs them with `llg_rt_run_finals()` AFTER
    /// `llg_rt_run()` returns ($finish / deadlock / no future events).
    pub(in crate::sim) final_spawns: Vec<String>,
    /// Stable owned VPI object identities captured before lowering storage is
    /// optimized. Empty for hand-built IR fixtures that do not enable VPI.
    pub(in crate::sim) vpi_objects: Vec<IrVpiObject>,
    /// Interned typespecs the catalog objects name (IEEE 1800-2009 37.23).
    pub(in crate::sim) vpi_typespecs: Vec<IrVpiTypespec>,
    /// The typedefs each scope declares, in declaration order: the scope's
    /// catalog key and the typespec of the typedef (37.10 detail 1).
    pub(in crate::sim) vpi_scope_typedefs: Vec<(String, usize)>,
    /// The objects each scope's import declarations supplied to name
    /// references (37.12 detail 4), in declaration order: the scope's
    /// catalog key and the object.
    pub(in crate::sim) vpi_scope_imports: Vec<(String, IrVpiImport)>,
    /// Value shapes and class layouts of the dynamic catalog objects
    /// (strings, handles, containers, class objects; 37.17, 37.29).
    pub(in crate::sim) vpi_dynamic: IrVpiDynamic,
    /// Expression and statement objects (IEEE 1800-2009 37.54-37.74),
    /// captured only for models generated for VPI applications
    /// (`CodegenOptions::vpi`); empty otherwise.
    pub(in crate::sim) vpi_code: Vec<IrVpiCode>,
    /// Source files the [`IrVpiCode::file`] entries name.
    pub(in crate::sim) vpi_code_files: Vec<String>,
    /// UDP definitions (37.32), captured with the code tables.
    pub(in crate::sim) vpi_udps: Vec<IrVpiUdp>,
    /// The [`Self::vpi_code`] entry of each source subroutine call, by the
    /// call's design node ([`IrCallExpr::vpi_call`]): the
    /// `vpiOrigin` of the frames it activates (37.39). Captured with the
    /// code tables.
    pub(in crate::sim) vpi_call_rows: std::collections::HashMap<u32, u32>,
    /// Type-only VPI call sites run through compiletf/sizetf before the
    /// generated scheduler starts. Empty for hand-built IR fixtures.
    pub(in crate::sim) vpi_compile_calls: Vec<IrVpiCompileCall>,
    /// Built-in system subroutines run natively, by name, with their first
    /// call site; checked against VPI registrations at startup. Empty for
    /// hand-built IR fixtures.
    pub(in crate::sim) vpi_builtin_calls: Vec<IrVpiBuiltinCall>,
    /// Whether the model emits its VPI object catalog. Generation clears it,
    /// with `vpi_objects`, when no application can reach the catalog: no
    /// user system task call site and no `CodegenOptions::vpi`.
    pub(in crate::sim) vpi_catalog: bool,
    /// Whether every delay the catalog names is writable runtime storage
    /// (models generated for VPI applications), which `vpi_put_delays`
    /// needs.
    pub(in crate::sim) vpi_delays_writable: bool,
    /// The min:typ:max operand the model's delays use (0 min, 1 typ, 2
    /// max), which `vpi_put_delays` takes from min:typ:max values.
    pub(in crate::sim) vpi_delay_select: u8,
    /// Random streams the model observes; set by lowering.
    pub(in crate::sim) random: IrRandomUse,
    /// The storage whose current-slot edge history some statement reads, by
    /// the C name its wait sources use: the signal events of clocking drives
    /// and clocking cycle waits (`##N`, IEEE 1800-2009 14.11, 14.16) and the
    /// signals of assertion clock pulses. Startup registers each one with the
    /// runtime, which records edge history only for registered storage, so a
    /// change of any other storage costs no history entry or record. Set by
    /// lowering; validation rejects a reader whose storage is missing here.
    pub(in crate::sim) clocking_history: std::collections::BTreeSet<String>,
    /// Constraint problems of randomize calls (IEEE 1800-2009 18), one per
    /// call site and dynamic class; each owns one runtime solver session.
    pub(in crate::sim) rand_problems: Vec<IrRandProblem>,
    /// Call sites of the problems fed by a shared feed function
    /// ([`IrFunc::rand_feed`]); a call passes its index as the feed's
    /// first formal.
    pub(in crate::sim) rand_sites: Vec<IrRandSite>,
    /// Active free checker variables, ascending: assertions and other
    /// sampled contexts read their current value (IEEE 1800-2009 17.7.2).
    pub(in crate::sim) free_variables: Vec<usize>,
    /// Assume-based randomization of active free checker variables, one set
    /// per checker instance that has them.
    pub(in crate::sim) free_sets: Vec<IrFreeSet>,
    /// Elaborated covergroup declarations (IEEE 1800-2009 19), indexed by
    /// coverage statements and queries.
    pub(in crate::sim) covergroups: Vec<IrCovergroup>,
    /// Covergroup declaration identities whose instances type coverage merges.
    pub(in crate::sim) coverage_types: Vec<IrCoverageType>,
    /// Assertion coverage items and the instance hierarchy of `$coverage_*`
    /// scopes (40.3.2). Present only when the design calls a coverage
    /// access function or the model emits its VPI catalog, so other models
    /// pay nothing for assertion coverage. Set by lowering.
    pub(in crate::sim) assertion_coverage: Option<IrAssertionCoverage>,
    /// Instantiated scopes holding DPI-C import or export declarations, in
    /// ascending byte order of their names; an `svScope` names one (SV
    /// Annex H.9). Set by lowering.
    pub(in crate::sim) dpi_scopes: Vec<IrDpiScope>,
    /// Source positions of context import calls for `svGetCallerInfo`
    /// (H.9.3). Set by lowering.
    pub(in crate::sim) dpi_sites: Vec<IrDpiSite>,
    /// Per signal index, whether the variable's nonblocking updates go to a
    /// static shadow instead of queued records; signals beyond the end have
    /// none. Set by lowering (`codegen/lowering/statements/nba_shadows.rs`).
    pub(in crate::sim) nba_shadows: Vec<bool>,
    /// Per array index, which cells' nonblocking updates go to a static
    /// table of shadows instead of queued records; arrays beyond the end
    /// have none. Set by lowering (`codegen/lowering/statements/nba_shadows.rs`).
    pub(in crate::sim) nba_element_shadows: Vec<IrElementShadows>,
}

/// The cells of an unpacked array that keep a static nonblocking shadow
/// ([`IrModel::nba_element_shadows`]), in one zeroed table per array.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::sim) enum IrElementShadows {
    /// None: each update of a cell queues a record.
    #[default]
    None,
    /// Every cell, at the entry of its offset: one process writes the array,
    /// at any index.
    All,
    /// The cells listed (ascending offsets), each at the entry of its
    /// position in the list: every write of the array selects a constant
    /// cell, and one process writes each listed cell. The table holds only
    /// the cells that have such a writer.
    Cells(Vec<u64>),
}

impl IrElementShadows {
    /// The number of entries of the table (0: none).
    pub(in crate::sim) fn entries(&self, array: &IrArray) -> u64 {
        match self {
            IrElementShadows::None => 0,
            IrElementShadows::All => array.total,
            IrElementShadows::Cells(cells) => cells.len() as u64,
        }
    }
}

/// Where the nonblocking update of one cell goes
/// ([`IrModel::nba_cell_shadow`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::sim) enum IrCellShadow {
    /// The table entry of the cell's offset, found at run time.
    Offset,
    /// This table entry.
    Entry(u64),
}

/// One instantiated scope of DPI-C declarations (SV Annex H.9.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrDpiScope {
    /// Fully qualified scope name, as `svGetNameFromScope` returns it.
    pub(in crate::sim) name: String,
    /// Time unit of the scope in femtoseconds (`svGetTime`, `svGetTimeUnit`).
    pub(in crate::sim) unit_fs: u64,
    /// Time precision of the scope in femtoseconds (`svGetTimePrecision`).
    pub(in crate::sim) precision_fs: u64,
}

impl IrDpiScope {
    pub fn new(name: String, unit_fs: u64, precision_fs: u64) -> Self {
        Self {
            name,
            unit_fs,
            precision_fs,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn unit_fs(&self) -> u64 {
        self.unit_fs
    }

    pub fn precision_fs(&self) -> u64 {
        self.precision_fs
    }
}

/// The source file and line of one context import call (H.9.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrDpiSite {
    pub(in crate::sim) file: String,
    pub(in crate::sim) line: u32,
}

impl IrDpiSite {
    pub fn new(file: String, line: u32) -> Self {
        Self { file, line }
    }
}

/// Which random streams a model observes (SV 18.14). Each flag enables a
/// per-object cost only in models that can observe its effect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IrRandomUse {
    /// Thread streams are drawn or inspected, so object creation consumes
    /// the creating thread's next value (18.14.1 object stability).
    pub threads: bool,
    /// Object streams are seeded or inspected, so every class object keeps
    /// its own stream state.
    pub objects: bool,
}

/// Staging tables for constructing an [`IrModel`].
///
/// These fields deliberately carry no invariant by themselves. Pass the
/// completed value to [`IrModel::from_parts`], which validates every table
/// index, storage shape, process registration, and nested IR node before it
/// returns an invariant-bearing model.
#[derive(Clone, Debug, Default)]
pub struct IrModelParts {
    pub waveform: bool,
    pub wave_start: Option<IrWaveStart>,
    pub wave_variables: Vec<IrWaveVariable>,
    pub signals: Vec<IrSignal>,
    pub net_groups: Vec<IrNetGroup>,
    pub arrays: Vec<IrArray>,
    pub containers: Vec<IrContainer>,
    pub objects: Vec<IrObject>,
    pub classes: Vec<IrClass>,
    pub native_accesses: Vec<IrNativeAccess>,
    pub class_allocations: Vec<IrClassAllocation>,
    pub virtual_interfaces: Vec<IrVirtualInterface>,
    pub udp_tables: Vec<IrUdpTable>,
    pub events: Vec<IrEvent>,
    pub funcs: Vec<IrFunc>,
    pub assertions: Vec<IrAssertion>,
    pub sampled_clocks: Vec<IrSampledClock>,
    pub sampled_domains: Vec<IrSampledDomain>,
    pub processes: Vec<IrProcess>,
    pub init_steps: Vec<IrInitStep>,
    pub spawns: Vec<String>,
    pub final_spawns: Vec<String>,
    /// See [`IrModel`]'s `clocking_history`.
    pub clocking_history: std::collections::BTreeSet<String>,
}

impl IrModel {
    /// Start an incrementally lowered model with a valid scheduler precision.
    pub fn new(design_name: String, precision_fs: u64) -> Result<Self, IrValidationError> {
        Self::from_parts(design_name, precision_fs, IrModelParts::default())
    }

    /// Build a complete model and validate all representation invariants.
    pub fn from_parts(
        design_name: String,
        precision_fs: u64,
        parts: IrModelParts,
    ) -> Result<Self, IrValidationError> {
        if precision_fs == 0 {
            return Err(IrValidationError::new(
                "precision_fs",
                "scheduler precision must be non-zero",
            ));
        }
        let model = Self {
            design_name,
            precision_fs,
            waveform: parts.waveform || parts.wave_start.is_some(),
            wave_start: parts.wave_start,
            wave_deltas: false,
            wave_variables: parts.wave_variables,
            signals: parts.signals,
            net_groups: parts.net_groups,
            arrays: parts.arrays,
            containers: parts.containers,
            objects: parts.objects,
            classes: parts.classes,
            native_accesses: parts.native_accesses,
            native_types: Vec::new(),
            native_values: Vec::new(),
            pattern_types: Vec::new(),
            pattern_classes: Vec::new(),
            class_allocations: parts.class_allocations,
            virtual_interfaces: parts.virtual_interfaces,
            udp_tables: parts.udp_tables,
            udp_states: Vec::new(),
            module_paths: Vec::new(),
            switch_network: IrSwitchNetwork::default(),
            path_pulse: IrPathPulseOptions::default(),
            timing_checks: Vec::new(),
            timing_check_options: IrTimingCheckOptions::default(),
            timing_doorbell: None,
            sdf_annotations: Vec::new(),
            sdf_startup: Vec::new(),
            sdf_gate_delays: Vec::new(),
            sdf_loads: Vec::new(),
            events: parts.events,
            funcs: parts.funcs,
            assertions: parts.assertions,
            sampled_clocks: parts.sampled_clocks,
            sampled_domains: parts.sampled_domains,
            processes: parts.processes,
            redrives: Vec::new(),
            init_steps: parts.init_steps,
            spawns: parts.spawns,
            final_spawns: parts.final_spawns,
            vpi_objects: Vec::new(),
            vpi_typespecs: Vec::new(),
            vpi_scope_typedefs: Vec::new(),
            vpi_scope_imports: Vec::new(),
            vpi_dynamic: IrVpiDynamic::default(),
            vpi_code: Vec::new(),
            vpi_code_files: Vec::new(),
            vpi_udps: Vec::new(),
            vpi_call_rows: Default::default(),
            vpi_compile_calls: Vec::new(),
            vpi_builtin_calls: Vec::new(),
            vpi_catalog: true,
            vpi_delays_writable: false,
            vpi_delay_select: 1,
            random: IrRandomUse::default(),
            clocking_history: parts.clocking_history,
            rand_problems: Vec::new(),
            rand_sites: Vec::new(),
            free_variables: Vec::new(),
            free_sets: Vec::new(),
            covergroups: Vec::new(),
            coverage_types: Vec::new(),
            assertion_coverage: None,
            dpi_scopes: Vec::new(),
            dpi_sites: Vec::new(),
            nba_shadows: Vec::new(),
            nba_element_shadows: Vec::new(),
        };
        model.validate()?;
        Ok(model)
    }

    pub fn design_name(&self) -> &str {
        &self.design_name
    }
    pub fn precision_fs(&self) -> u64 {
        self.precision_fs
    }
    pub fn waveform_enabled(&self) -> bool {
        self.waveform
    }
    /// Driver-requested dumping from time zero, if any.
    pub fn wave_start(&self) -> Option<&IrWaveStart> {
        self.wave_start.as_ref()
    }
    pub fn signals(&self) -> &[IrSignal] {
        &self.signals
    }
    /// Whether `signal` is an active free checker variable, which sampled
    /// contexts read with its current value (IEEE 1800-2009 17.7.2).
    pub fn reads_current_value(&self, signal: usize) -> bool {
        !self.free_variables.is_empty() && self.free_variables.binary_search(&signal).is_ok()
    }
    pub fn free_sets(&self) -> &[IrFreeSet] {
        &self.free_sets
    }
    /// Shared combinational UDP definitions in deterministic lowering order.
    pub fn udp_tables(&self) -> &[IrUdpTable] {
        &self.udp_tables
    }
    /// Definition index of every sequential UDP instance state.
    pub fn udp_states(&self) -> &[usize] {
        &self.udp_states
    }
    /// Module path sets, one per module instance with simple paths.
    pub fn module_paths(&self) -> &[IrModulePathSet] {
        &self.module_paths
    }
    /// The design's bidirectional pass switches.
    pub fn switch_network(&self) -> &IrSwitchNetwork {
        &self.switch_network
    }
    /// Global pulse controls of the module paths.
    pub fn path_pulse(&self) -> IrPathPulseOptions {
        self.path_pulse
    }
    /// Timing check sets, one per module instance with timing checks.
    pub fn timing_checks(&self) -> &[IrTimingCheckSet] {
        &self.timing_checks
    }
    /// Global timing check controls.
    pub fn timing_check_options(&self) -> IrTimingCheckOptions {
        self.timing_check_options
    }
    /// The signal that wakes the timing process.
    pub fn timing_doorbell(&self) -> Option<usize> {
        self.timing_doorbell
    }
    /// SDF annotations, by [`IrStmt::SdfAnnotate`] index.
    pub fn sdf_annotations(&self) -> &[IrSdfAnnotation] {
        &self.sdf_annotations
    }
    /// Annotations applied before simulation starts (`--sdf`), in order.
    pub fn sdf_startup(&self) -> &[u32] {
        &self.sdf_startup
    }
    /// Writable delays of the annotated gates, by slot.
    pub fn sdf_gate_delays(&self) -> &[IrTransitionDelay] {
        &self.sdf_gate_delays
    }
    /// Load port bits with interconnect delays, by [`IrSdfTarget::Load`]
    /// index.
    pub fn sdf_loads(&self) -> &[IrSdfLoad] {
        &self.sdf_loads
    }
    pub fn net_groups(&self) -> &[IrNetGroup] {
        &self.net_groups
    }
    pub fn arrays(&self) -> &[IrArray] {
        &self.arrays
    }
    pub fn containers(&self) -> &[IrContainer] {
        &self.containers
    }
    pub fn events(&self) -> &[IrEvent] {
        &self.events
    }

    pub fn virtual_interfaces(&self) -> &[IrVirtualInterface] {
        &self.virtual_interfaces
    }
    pub fn funcs(&self) -> &[IrFunc] {
        &self.funcs
    }
    pub fn assertions(&self) -> &[IrAssertion] {
        &self.assertions
    }
    /// Whether each concurrent assertion, by index, is registered and
    /// evaluated at its clock. One whose attempts all pass unseen
    /// ([`IrAssertion::attempts_pass_unseen`]) is not, unless the model keeps
    /// assertion coverage tables (VPI or `$coverage_*`, which count and call
    /// back every attempt) or a free checker variable set names it. Its
    /// actions are still rendered, but nothing references them. Decided on
    /// the optimized model, whose folding makes parameter checks constant.
    pub fn evaluated_assertions(&self) -> Vec<bool> {
        let assumed = self.free_set_assumes();
        self.assertions
            .iter()
            .map(|assertion| {
                !assertion.attempts_pass_unseen()
                    || self.assertion_coverage.is_some()
                    || (assertion.kind() == IrConcurrentAssertionKind::Assume
                        && assumed.contains(&assertion.identity()))
            })
            .collect()
    }
    /// The identities of the assumes some free checker variable set names.
    pub fn free_set_assumes(&self) -> std::collections::HashSet<u64> {
        self.free_sets
            .iter()
            .flat_map(|set| set.assumes().iter().copied())
            .inspect(|_| crate::work::count(crate::work::Work::FreeSetAssumes, 1))
            .collect()
    }
    pub fn sampled_domains(&self) -> &[IrSampledDomain] {
        &self.sampled_domains
    }
    pub fn sampled_clocks(&self) -> &[IrSampledClock] {
        &self.sampled_clocks
    }
    pub fn processes(&self) -> &[IrProcess] {
        &self.processes
    }
    pub fn init_steps(&self) -> &[IrInitStep] {
        &self.init_steps
    }
    pub fn spawns(&self) -> &[String] {
        &self.spawns
    }
    pub fn final_spawns(&self) -> &[String] {
        &self.final_spawns
    }

    pub fn vpi_objects(&self) -> &[IrVpiObject] {
        &self.vpi_objects
    }

    pub fn vpi_typespecs(&self) -> &[IrVpiTypespec] {
        &self.vpi_typespecs
    }

    pub fn vpi_dynamic(&self) -> &IrVpiDynamic {
        &self.vpi_dynamic
    }

    pub fn vpi_code(&self) -> &[IrVpiCode] {
        &self.vpi_code
    }

    pub fn vpi_code_files(&self) -> &[String] {
        &self.vpi_code_files
    }

    pub fn vpi_udps(&self) -> &[IrVpiUdp] {
        &self.vpi_udps
    }

    pub fn vpi_compile_calls(&self) -> &[IrVpiCompileCall] {
        &self.vpi_compile_calls
    }

    pub fn dpi_scopes(&self) -> &[IrDpiScope] {
        &self.dpi_scopes
    }

    pub fn dpi_sites(&self) -> &[IrDpiSite] {
        &self.dpi_sites
    }

    /// Whether DPI-C calls cross a context boundary: some import is
    /// `context` or some subroutine is exported. Only then do import calls
    /// save, set and restore the call-chain state (SV 35.5.3); otherwise no
    /// foreign code can observe it.
    pub fn dpi_context_used(&self) -> bool {
        self.dpi_exports_used()
            || self
                .funcs
                .iter()
                .any(|function| function.dpi.as_ref().is_some_and(IrDpiImport::is_context))
    }

    /// Whether foreign code can call back: some subroutine is exported.
    pub fn dpi_exports_used(&self) -> bool {
        self.funcs
            .iter()
            .any(|function| function.dpi_export.is_some())
    }

    pub fn signal(&self, idx: usize) -> &IrSignal {
        &self.signals[idx]
    }

    /// Whether signal `idx` keeps a static nonblocking shadow
    /// ([`IrModel::nba_shadows`]).
    pub(in crate::sim) fn nba_shadowed(&self, idx: usize) -> bool {
        self.nba_shadows.get(idx).copied().unwrap_or(false)
    }

    /// The static nonblocking shadows of the cells of array `idx`
    /// ([`IrModel::nba_element_shadows`]).
    pub(in crate::sim) fn nba_element_shadows(&self, idx: usize) -> &IrElementShadows {
        self.nba_element_shadows
            .get(idx)
            .unwrap_or(&IrElementShadows::None)
    }

    /// The shadow entry the nonblocking updates of the cell of array `arr`
    /// that `indices` select go to, if that cell keeps one.
    pub(in crate::sim) fn nba_cell_shadow(
        &self,
        arr: usize,
        indices: &[IrExpr],
    ) -> Option<IrCellShadow> {
        match self.nba_element_shadows(arr) {
            IrElementShadows::None => None,
            IrElementShadows::All => Some(IrCellShadow::Offset),
            IrElementShadows::Cells(cells) => {
                let cell = self.arrays.get(arr)?.constant_cell(indices)?;
                let entry = cells.binary_search(&cell).ok()?;
                Some(IrCellShadow::Entry(entry as u64))
            }
        }
    }

    pub fn array(&self, idx: usize) -> &IrArray {
        &self.arrays[idx]
    }

    pub fn func(&self, idx: usize) -> &IrFunc {
        &self.funcs[idx]
    }

    pub fn net_group(&self, idx: usize) -> &IrNetGroup {
        &self.net_groups[idx]
    }

    /// The name a dependency on `signal` spells: its storage, or for a net
    /// alias view the view's visible cell, which the runtime refreshes
    /// through the ordinary signal writer whenever a bound group bit changes
    /// (`rt/scheduler/nets.c`, `llg_net_alias_refresh`).
    pub(in crate::sim) fn dependency_name(&self, signal: usize) -> String {
        let entry = &self.signals[signal];
        if entry.net_alias.is_empty() {
            entry.c_name.clone()
        } else {
            format!("llg_net_alias_{signal}.visible")
        }
    }

    /// By signal: whether its storage is a net-array cell
    /// ([`IrNetArray::stored`]), which the array declares, starts and
    /// releases.
    pub(in crate::sim) fn cell_stored_signals(&self) -> Vec<bool> {
        let mut stored = vec![false; self.signals.len()];
        for (_, signal) in self
            .arrays
            .iter()
            .filter_map(|array| array.net.as_ref())
            .flat_map(|net| &net.stored)
        {
            if let Some(entry) = stored.get_mut(*signal) {
                *entry = true;
            }
        }
        stored
    }

    pub fn event(&self, idx: usize) -> &IrEvent {
        &self.events[idx]
    }

    /// `(function name, spawn label)` pairs in spawn order.
    /// A spawn takes the label of the first process with its C name.
    pub fn spawn_list(&self) -> Vec<(&str, &str)> {
        // Index first-by-name once; a per-spawn search over every process
        // made this quadratic in the number of processes.
        let mut labels = std::collections::HashMap::with_capacity(self.processes.len());
        for process in &self.processes {
            labels
                .entry(process.c_name.as_str())
                .or_insert(process.label.as_str());
        }
        self.spawns
            .iter()
            .map(|f| (f.as_str(), labels.get(f.as_str()).copied().unwrap_or("")))
            .collect()
    }
}

#[cfg(test)]
mod tests;
