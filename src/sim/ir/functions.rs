//! Functions.

use super::*;

/// Deepest nest of calls inlined into a read-only evaluator callback.
pub(in crate::sim) const CALLBACK_CALL_DEPTH: usize = 32;

/// Most bodies the calls of one expression expand to in a read-only evaluator
/// callback. Every call is inlined, so a call graph with many paths to one
/// function would repeat its body once for each; beyond this the process
/// evaluates the expression with ordinary calls.
pub(in crate::sim) const CALLBACK_INLINED_CALLS: usize = 256;

/// Passing mode of a lowered function/task formal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrFormalMode {
    Input,
    Output,
    Inout,
    Ref,
}

/// A formal argument of a lowered function/task.
#[derive(Clone, Debug, PartialEq)]
pub struct IrFormal {
    /// `true` for output/inout formals (passed as `sv4_t* o{idx}`); `false`
    /// for inputs (passed by value as `sv4_t a{idx}`).  Indices are the
    /// formal's declaration position.
    pub(in crate::sim) is_out: bool,
    pub(in crate::sim) mode: IrFormalMode,
    /// Recursive fixed-value shape; its declaration-order payload uses `width` bits.
    /// Descriptor storage for a fixed value that exceeds packed transport.
    pub(in crate::sim) fixed_array: Option<usize>,
    /// Descriptor-backed native value bound to this formal in the callee
    /// (`llg_value_t*`); index into [`super::IrModel::native_values`].
    pub(in crate::sim) native_value: Option<usize>,
    /// Companion containers of `native_value` (see
    /// [`super::IrNativeValue::companions`]); each is one more `void*` C
    /// parameter right after the value's own, passed like a container formal.
    pub(in crate::sim) native_companions: Vec<usize>,
    /// Real fixed-array storage bound to this formal in the callee (a
    /// `double*` C parameter); index into [`super::IrModel::arrays`]. Real
    /// arrays keep numeric cells and never use the packed fixed-value ABI.
    pub(in crate::sim) real_array: Option<usize>,
    /// Resizable container bound to this formal in the callee (a `void*` C
    /// parameter naming caller-created storage of the same container type);
    /// index into [`super::IrModel::containers`]. The caller copies inputs
    /// in and outputs back, so the callee owns a private value.
    pub(in crate::sim) container: Option<usize>,
    pub(in crate::sim) fixed_shape: Option<IrContainerElement>,
    /// Default fixed payload, preserving each unpacked leaf's state domain.
    pub(in crate::sim) fixed_default: Option<IrConst>,
    /// `true` only for a `const ref` formal.
    pub(in crate::sim) const_ref: bool,
    /// `true` only for a `ref static` formal.
    pub(in crate::sim) ref_static: bool,
    pub(in crate::sim) width: u32,
    pub(in crate::sim) signed: bool,
    pub(in crate::sim) two_state: bool,
    /// Native real formal; width/signedness are unused when set.
    pub(in crate::sim) real: bool,
    /// `true` for a `shortreal` formal. The value is rounded at the formal
    /// storage boundary, just like a shortreal signal.
    pub(in crate::sim) shortreal: bool,
    /// Non-integral native pointer formal; width/signedness are unused.
    pub(in crate::sim) chandle: bool,
    /// Named-event formal. An input is a by-value `llg_event_t` naming the
    /// caller's event object (`IrCallArg::EventVal`, `IrEventRef::Formal`); an
    /// output, inout or ref event formal is the caller's handle address
    /// (`IrCallArg::EventAddr`).
    pub(in crate::sim) event: bool,
    /// For a `ref` event formal: a `sv4_t* d{idx}` parameter follows the
    /// address, naming the change marker of the object whose property the
    /// formal binds (NULL for an event variable), and a rebinding publishes
    /// it at once. Set model-wide, so overrides and forwarding agree, only
    /// when a class event property is bound to a `ref` formal and some wait
    /// reads such a property's identity; no other model pays for it.
    pub(in crate::sim) event_marker: bool,
    /// For a native record `ref` formal a task waits on, bound to an element:
    /// a `sv4_t* d{idx}` parameter follows the value and its companions,
    /// naming the change marker of the element reference. It toggles when
    /// the element's container changes, and the wait re-reads the record.
    pub(in crate::sim) record_marker: bool,
    /// Native arbitrary-byte string formal. String formals use
    /// `llg_string_t` values/pointers rather than packed storage.
    pub(in crate::sim) string: bool,
    /// For a packed or real output/inout formal that a detached fork branch
    /// shares, or a string or handle output/inout formal that any fork branch
    /// names: the local naming the shared frame cell that holds its value
    /// during the activation. The callee creates the cell from `o{idx}` at
    /// entry, outside the body's scopes, and copies it back at return. For a
    /// container or by-value native record formal that any fork branch
    /// names: its shared capture name; the callee copies the caller's value
    /// (and a record's companion containers) into a shared frame the same
    /// way, and copies an output back at return.
    pub(in crate::sim) shared_local: Option<String>,
    /// For a shared string formal: a wait can observe it, so its shared
    /// frame owns a change marker (see [`super::IrStmt::SharedString`]).
    pub(in crate::sim) shared_observed: bool,
}

/// Owned DPI-C linkage qualifiers and foreign C-layer types attached to one
/// imported subroutine.
///
/// The generated wrapper keeps this metadata separate from the internal
/// simulator calling convention: each formal still travels as its internal
/// value (a packed payload for aggregates, or the native value, real array
/// or container of an aggregate outside the payload), and the thunk converts
/// it to the foreign representation in [`Self::formals`]. `pure` and `context` remain
/// available to effect analysis and diagnostics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrDpiImport {
    pub(in crate::sim) c_name: String,
    pub(in crate::sim) context: bool,
    pub(in crate::sim) pure: bool,
    /// Foreign type of each declared formal, in declaration order.
    pub(in crate::sim) formals: Vec<IrDpiType>,
    /// Foreign result type; `None` for a void function. An imported task
    /// returns the C `int` of the disable protocol (SV 35.5.4), which this
    /// does not record.
    pub(in crate::sim) ret: Option<IrDpiType>,
    /// Index into [`super::IrModel::dpi_scopes`] of the instantiated scope
    /// holding the declaration: a context call runs in it (SV 35.5.3).
    pub(in crate::sim) scope: Option<usize>,
    /// See [`IrDpiImport::with_record_columns`].
    pub(in crate::sim) record_columns: Vec<Vec<usize>>,
}

impl IrDpiImport {
    pub fn new(
        c_name: String,
        context: bool,
        pure: bool,
        formals: Vec<IrDpiType>,
        ret: Option<IrDpiType>,
    ) -> Self {
        Self {
            c_name,
            context,
            pure,
            formals,
            ret,
            scope: None,
            record_columns: Vec::new(),
        }
    }

    /// The same import with, for each declared formal of a column-layout
    /// record, the positions in [`IrFunc::formals`] of its columns in member
    /// order (empty for any other formal). The foreign value is the record's
    /// payload, so one foreign parameter stands for all of them.
    pub fn with_record_columns(mut self, columns: Vec<Vec<usize>>) -> Self {
        self.record_columns = columns;
        self
    }

    /// Column positions of declared formal `index`.
    pub fn record_columns(&self, index: usize) -> &[usize] {
        self.record_columns.get(index).map_or(&[], Vec::as_slice)
    }

    /// The same import declared in DPI scope `scope`.
    pub fn with_scope(mut self, scope: Option<usize>) -> Self {
        self.scope = scope;
        self
    }

    pub fn scope(&self) -> Option<usize> {
        self.scope
    }

    pub fn c_name(&self) -> &str {
        &self.c_name
    }

    pub fn is_context(&self) -> bool {
        self.context
    }

    pub fn is_pure(&self) -> bool {
        self.pure
    }

    pub fn formals(&self) -> &[IrDpiType] {
        &self.formals
    }

    pub fn ret(&self) -> Option<&IrDpiType> {
        self.ret.as_ref()
    }

    /// Whether an open-array formal still has an unsized dimension: such an
    /// import is a template that each call specializes for its actuals.
    pub fn is_open_template(&self) -> bool {
        self.formals.iter().any(IrDpiType::is_unsized)
    }
}

/// A SystemVerilog subroutine that foreign code may call through a DPI-C
/// export declaration (SV 35.7, 35.8).
///
/// Every instance of the declaring scope has its own exported subroutine;
/// the generated C entry point `c_name` selects one by the context scope of
/// the calling import call chain. A subroutine exported from several scopes
/// has one entry point (35.4), so all of them share these foreign types.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrDpiExport {
    pub(in crate::sim) c_name: String,
    /// Foreign type of each declared formal, in declaration order.
    pub(in crate::sim) formals: Vec<IrDpiType>,
    /// Foreign result type; `None` for a void function. An exported task
    /// returns the C `int` of the disable protocol (35.8, 35.9).
    pub(in crate::sim) ret: Option<IrDpiType>,
    /// Index into [`super::IrModel::dpi_scopes`] of the declaring scope.
    pub(in crate::sim) scope: usize,
    /// For each formal of a static subroutine passed by address, the C name
    /// of its persistent formal storage: such a subroutine reads inouts from
    /// and writes outputs to that storage, which its callers fill and read.
    pub(in crate::sim) storage: Vec<Option<String>>,
    /// See [`IrDpiImport::with_record_columns`].
    pub(in crate::sim) record_columns: Vec<Vec<usize>>,
}

impl IrDpiExport {
    pub fn new(
        c_name: String,
        formals: Vec<IrDpiType>,
        ret: Option<IrDpiType>,
        scope: usize,
    ) -> Self {
        Self {
            c_name,
            formals,
            ret,
            scope,
            storage: Vec::new(),
            record_columns: Vec::new(),
        }
    }

    /// The same export with the column positions of each declared formal,
    /// see [`IrDpiImport::with_record_columns`].
    pub fn with_record_columns(mut self, columns: Vec<Vec<usize>>) -> Self {
        self.record_columns = columns;
        self
    }

    /// Column positions of declared formal `index`.
    pub fn record_columns(&self, index: usize) -> &[usize] {
        self.record_columns.get(index).map_or(&[], Vec::as_slice)
    }

    /// The same export with the persistent storage of each formal.
    pub fn with_storage(mut self, storage: Vec<Option<String>>) -> Self {
        self.storage = storage;
        self
    }

    /// Persistent storage of formal `index`, see [`Self::with_storage`].
    pub fn storage(&self, index: usize) -> Option<&str> {
        self.storage.get(index).and_then(Option::as_deref)
    }

    pub fn c_name(&self) -> &str {
        &self.c_name
    }

    pub fn formals(&self) -> &[IrDpiType] {
        &self.formals
    }

    pub fn ret(&self) -> Option<&IrDpiType> {
        self.ret.as_ref()
    }

    pub fn scope(&self) -> usize {
        self.scope
    }
}

/// The C-layer representation of one DPI value (SV Annex H.7).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum IrDpiType {
    /// Scalar `bit`: an `svBit` code.
    Bit,
    /// Scalar `logic`/`reg`: an `svLogic` code.
    Logic,
    /// `byte`, `shortint`, `int`, `longint` (also as an enumeration base):
    /// the C integer of `bytes` bytes.
    Int {
        bytes: u8,
        signed: bool,
    },
    Real,
    ShortReal,
    Chandle,
    String,
    /// Any other packed type, in canonical `svBitVecVal`/`svLogicVecVal`
    /// chunks (H.7.7).
    Vector {
        width: u32,
        logic: bool,
    },
    /// A sized unpacked array, dimensions slowest first with their declared
    /// ranges; C layout in natural order (H.7.6).
    Array {
        dims: Vec<(i32, i32)>,
        element: Box<IrDpiType>,
    },
    /// An unpacked structure with the C compiler's layout (H.7.8).
    Struct(Vec<IrDpiType>),
    /// An open-array formal passed by `svOpenArrayHandle` (H.12). A template
    /// marks an unsized unpacked dimension with `None`; a call
    /// specialization carries the actual's ranges.
    Open {
        dims: Vec<Option<(i32, i32)>>,
        element: Box<IrDpiType>,
    },
    /// The unsized packed dimension of a template open array; a call
    /// specialization replaces it with the actual's linearized `Vector`.
    OpenPacked {
        logic: bool,
    },
    /// An open-array formal specialized for a dynamic array or queue actual
    /// (SV 7.7): its one dimension is the container's, `[0:size-1]` with the
    /// size it has at the call.
    OpenDynamic {
        element: Box<IrDpiType>,
    },
}

impl IrDpiType {
    /// Whether a dimension or packed width is still unsized.
    pub fn is_unsized(&self) -> bool {
        match self {
            Self::OpenPacked { .. } => true,
            Self::Open { dims, element } => {
                dims.iter().any(Option::is_none) || element.is_unsized()
            }
            Self::Array { element, .. } | Self::OpenDynamic { element, .. } => element.is_unsized(),
            Self::Struct(members) => members.iter().any(Self::is_unsized),
            _ => false,
        }
    }

    /// Bits of this value in the internal packed payload, or `None` for a
    /// type outside the payload (real, string, chandle, a container's
    /// run-time size) or still unsized.
    pub fn payload_width(&self) -> Option<u64> {
        match self {
            Self::Bit | Self::Logic => Some(1),
            Self::Int { bytes, .. } => Some(u64::from(*bytes) * 8),
            Self::Vector { width, .. } => Some(u64::from(*width)),
            Self::Array { dims, element } => {
                let mut total = element.payload_width()?;
                for (left, right) in dims {
                    total = total.checked_mul(dimension_size(*left, *right))?;
                }
                Some(total)
            }
            Self::Open { dims, element } => {
                let mut total = element.payload_width()?;
                for dim in dims {
                    let (left, right) = (*dim)?;
                    total = total.checked_mul(dimension_size(left, right))?;
                }
                Some(total)
            }
            Self::Struct(members) => members
                .iter()
                .try_fold(0u64, |sum, member| sum.checked_add(member.payload_width()?)),
            Self::Real
            | Self::ShortReal
            | Self::Chandle
            | Self::String
            | Self::OpenPacked { .. }
            | Self::OpenDynamic { .. } => None,
        }
    }
}

/// Element count of one `[left:right]` dimension.
pub(in crate::sim) fn dimension_size(left: i32, right: i32) -> u64 {
    (i64::from(left) - i64::from(right)).unsigned_abs() + 1
}

/// Formal of a randomize feed function ([`IrFunc::rand_feed`]) holding the
/// calling site's index, a 32-bit unsigned two-state input. The C function
/// takes it as a `uint32_t`, since the call passes a constant.
pub(in crate::sim) const RAND_FEED_SITE: usize = 0;
/// Formal of a randomize feed function receiving the randomize status, a
/// 32-bit signed two-state output written through the caller's address.
pub(in crate::sim) const RAND_FEED_STATUS: usize = 1;
/// C parameter of a randomize feed function holding [`RAND_FEED_SITE`]. A
/// feed lowered in its caller's context ([`IrFunc::caller_frame`]) also
/// takes the caller's own formal parameters (`a0`, `o1`, `r2`, ...), so its
/// own parameters have names no formal has.
pub(in crate::sim) const RAND_FEED_SITE_PARAM: &str = "_llg_site";
/// C parameter of a randomize feed function holding the address of the
/// status ([`RAND_FEED_STATUS`]); the feed body writes it as a local of this
/// name, which the emitter binds to the parameter.
pub(in crate::sim) const RAND_FEED_STATUS_PARAM: &str = "_llg_status";

/// The caller context of a randomize feed function lowered in its caller's
/// lexical scope: the feed of an inline-constraint call (IEEE 1800-2009
/// 18.7), whose constraints name the caller's variables. Its body names
/// storage exactly as the caller's code at the call would, and its only
/// call site passes that storage.
#[derive(Clone, Debug, PartialEq)]
pub struct IrCallerFrame {
    /// The subroutine whose formals the body names (formal reads resolve
    /// through its formal table, as in a fork branch); `None` when the call
    /// is in a process or a branch without formals.
    pub(in crate::sim) formals: Option<usize>,
    /// The caller's automatic storage the body names, in parameter order,
    /// each [`StorageOwnership::Borrowed`]: the call passes its address (a
    /// `ref` formal's descriptor, the caller's handle cell, a container or
    /// record) and the feed reads it in place. The feed never suspends, so
    /// the caller's activation outlives every use, and a read sees exactly
    /// what the caller's code reads at that point.
    pub(in crate::sim) captures: Vec<IrCapture>,
}

impl IrCallerFrame {
    pub fn new(formals: Option<usize>, captures: Vec<IrCapture>) -> Self {
        Self { formals, captures }
    }

    pub fn formals(&self) -> Option<usize> {
        self.formals
    }

    pub fn captures(&self) -> &[IrCapture] {
        &self.captures
    }
}

impl IrFormal {
    /// The formals of a randomize feed function, in order: the site index
    /// ([`RAND_FEED_SITE`]) and the status ([`RAND_FEED_STATUS`]).
    pub fn rand_feed_formals() -> Vec<Self> {
        let mut site = Self::new(false, 32, false).expect("32 bits is a valid formal width");
        site.two_state = true;
        let mut status = Self::new(true, 32, true).expect("32 bits is a valid formal width");
        status.two_state = true;
        vec![site, status]
    }

    pub fn new(is_out: bool, width: u32, signed: bool) -> Result<Self, IrValidationError> {
        validate_width("formal.width", width)?;
        Ok(Self {
            is_out,
            mode: if is_out {
                IrFormalMode::Output
            } else {
                IrFormalMode::Input
            },
            const_ref: false,
            ref_static: false,
            fixed_array: None,
            native_value: None,
            native_companions: Vec::new(),
            real_array: None,
            container: None,
            fixed_shape: None,
            fixed_default: None,
            width,
            signed,
            two_state: false,
            real: false,
            shortreal: false,
            chandle: false,
            event: false,
            event_marker: false,
            record_marker: false,
            string: false,
            shared_local: None,
            shared_observed: false,
        })
    }

    pub fn is_out(&self) -> bool {
        self.is_out
    }
    pub fn mode(&self) -> IrFormalMode {
        self.mode
    }
    pub fn is_ref(&self) -> bool {
        self.mode == IrFormalMode::Ref
    }
    pub fn native_value(&self) -> Option<usize> {
        self.native_value
    }
    pub fn real_array(&self) -> Option<usize> {
        self.real_array
    }
    pub fn is_const_ref(&self) -> bool {
        self.is_ref() && self.const_ref
    }
    pub fn is_ref_static(&self) -> bool {
        self.is_ref() && self.ref_static
    }
    pub fn is_address(&self) -> bool {
        self.is_out || self.is_ref()
    }
    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn signed(&self) -> bool {
        self.signed
    }
    pub fn is_event(&self) -> bool {
        self.event
    }
    pub fn is_string(&self) -> bool {
        self.string
    }
}

/// Persistent function/task local (`_l{n}` or `_i{site}_{n}`).
#[derive(Clone, Debug, PartialEq)]
pub struct IrLocal {
    pub(in crate::sim) fixed_default: Option<IrConst>,
    pub(in crate::sim) c_name: String,
    pub(in crate::sim) width: u32,
    pub(in crate::sim) signed: bool,
    pub(in crate::sim) two_state: bool,
    pub(in crate::sim) real: bool,
    pub(in crate::sim) shortreal: bool,
    /// Native string storage; width/signedness are unused when set.
    pub(in crate::sim) string: bool,
    /// Legacy inline initializer for IRs that model local storage directly;
    /// lowered declarations use [`IrInitialization`] so runtime values keep
    /// their declaration and scheduling metadata.
    pub(in crate::sim) initial: Option<IrExpr>,
}

impl IrLocal {
    pub fn new(c_name: String, width: u32, signed: bool) -> Result<Self, IrValidationError> {
        validate_width("local.width", width)?;
        Ok(Self {
            c_name,
            width,
            signed,
            two_state: false,
            real: false,
            shortreal: false,
            string: false,
            initial: None,
            fixed_default: None,
        })
    }

    pub fn c_name(&self) -> &str {
        &self.c_name
    }
    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn signed(&self) -> bool {
        self.signed
    }
}

/// Where the value of one VPI automatic variable lives in an activation.
#[derive(Clone, Debug, PartialEq)]
pub enum IrVpiAutoStorage {
    /// The function-name return variable (`_ret`).
    Return,
    /// The method's receiver (`this`, a class handle).
    This,
    /// Formal `index` of the subprogram.
    Formal(usize),
    /// The body-scope automatic local with this IR name: a packed, real,
    /// string, class or chandle local.
    Local(String),
    /// The body-scope automatic container (dynamic array, queue or
    /// associative array, or a fixed-size array of strings or handles)
    /// with this index into [`IrModel::containers`].
    ///
    /// [`IrModel::containers`]: crate::sim::ir::IrModel
    Container(usize),
    /// The body-scope fixed-size activation array with this index into
    /// [`IrModel::arrays`]: its `double` cells (a real array) or its keyed
    /// container of packed cells.
    ///
    /// [`IrModel::arrays`]: crate::sim::ir::IrModel
    Array(usize),
    /// The body-scope unpacked structure kept as the activation record
    /// value with this index into [`IrModel::native_values`].
    ///
    /// [`IrModel::native_values`]: crate::sim::ir::IrModel
    NativeValue(usize),
    /// Listed without storage: a variable whose storage has no VPI form
    /// (a union or a structure kept as a descriptor-backed value).
    Unstored,
}

/// One automatic variable of a task or function frame (IEEE 1800-2009
/// 37.39 detail 1, `vpiAutomatics`): its source name, its design node and
/// where its value lives. Only models generated with the VPI catalog keep
/// these; the catalog capture fills the value shape and typespec.
#[derive(Clone, Debug, PartialEq)]
pub struct IrVpiAutomatic {
    pub(in crate::sim) name: String,
    pub(in crate::sim) line: u32,
    /// Design node of the declaration (the subprogram for its return
    /// variable and for `this`).
    pub(in crate::sim) node: u32,
    pub(in crate::sim) storage: IrVpiAutoStorage,
    /// Index into the VPI dynamic shapes of its value; `None` for a
    /// fixed-size unpacked array or a type without a VPI form.
    pub(in crate::sim) shape: Option<usize>,
    /// Index into [`IrModel::vpi_typespecs`](crate::sim::ir::IrModel).
    pub(in crate::sim) typespec: Option<usize>,
    /// Element count of a fixed-size unpacked array (its `vpiSize`).
    pub(in crate::sim) size: u32,
    /// `vpiArrayType` of an array variable, as a constant name.
    pub(in crate::sim) array_type: Option<&'static str>,
    /// The elements of a fixed-size unpacked array are signed.
    pub(in crate::sim) signed: bool,
    /// Index into the VPI dynamic shapes of the element of a fixed-size
    /// unpacked array of packed or real elements: what an element reads
    /// and writes when the array is kept as one packed image or as real
    /// cells.
    pub(in crate::sim) element: Option<usize>,
    /// A local of a block of the body: `name` is its path from the frame
    /// through the blocks (`blk.x`), and the frame does not list it
    /// (decision A19-D88).
    pub(in crate::sim) block: bool,
}

/// A lowered function or delay-free task: a static C function with a
/// recursion-depth guard.
#[derive(Clone, Debug, PartialEq)]
pub struct IrFunc {
    pub(in crate::sim) origin: crate::sim::semantic::Origin,
    pub(in crate::sim) return_default: Option<IrConst>,
    /// Optional model signal that owns a statically allocated numeric result
    /// when the result is also targeted by a continuous assignment.
    pub(in crate::sim) return_signal: Option<usize>,
    pub(in crate::sim) c_name: String,
    /// Runtime diagnostic spelling, independent of the internal C symbol.
    pub(in crate::sim) diagnostic_name: Option<String>,
    /// The retained definition is only a lowering template: every call
    /// reaches a specialization of it (an open-array DPI import, or a task
    /// waiting on a native record `ref` formal). It is not an independently
    /// callable execution frame.
    pub(in crate::sim) inline_expanded: bool,
    /// Automatic subprograms use fresh C locals per call; static subprograms
    /// retain their return/local storage across calls.
    pub(in crate::sim) automatic: bool,
    /// `true` for a task and `false` for a function, including a void
    /// function. Return storage alone cannot distinguish those two cases.
    pub(in crate::sim) is_task: bool,
    /// Distinguishes a chandle-returning function from a void function/task.
    pub(in crate::sim) ret_chandle: bool,
    /// Automatic function returning an owned SystemVerilog string.
    pub(in crate::sim) ret_string: bool,
    /// Return type; `None` for tasks and void functions.
    pub(in crate::sim) ret: Option<IrType>,
    /// Foreign DPI-C import contract. Imported functions use the same
    /// internal call ABI as ordinary subroutines and are rendered as thunks.
    pub(in crate::sim) dpi: Option<IrDpiImport>,
    /// DPI-C export contract: foreign code may call this subroutine through
    /// a generated C entry point.
    pub(in crate::sim) dpi_export: Option<IrDpiExport>,
    /// Class-method functions receive one hidden `void *` receiver before
    /// their ordinary formals. `None` denotes a module/package subprogram.
    pub(in crate::sim) receiver_class: Option<usize>,
    /// Stable slot assigned to virtual methods in one inheritance family.
    pub(in crate::sim) virtual_slot: Option<usize>,
    pub(in crate::sim) formals: Vec<IrFormal>,
    /// Indices of native record `ref` formals that this specialization binds
    /// to declaration-owned record storage at lowering (SIM-008). Calls pass
    /// [`super::IrCallArg::NativeRefBound`] for them and the body never uses
    /// their native values.
    pub(in crate::sim) bound_native_refs: Vec<usize>,
    /// Compiler-generated copies from static by-value input formals into
    /// their persistent storage. A read-only callback materializes these
    /// copies in its private formal bindings instead of publishing them to
    /// model storage.
    pub(in crate::sim) callback_private_formal_copies: Vec<(usize, usize)>,
    /// True when a static function's result can be recomputed in fresh
    /// callback storage without observing its persistent result from an
    /// earlier call. The lowering proof requires a read-free result and a
    /// result value established on every path.
    pub(in crate::sim) callback_return_independent: bool,
    /// Resolved-static locals in emission order (node-id sorted at lowering).
    /// Resolved-automatic locals remain declaration-site [`IrStmt::DeclLocal`]
    /// operations so nested block reentry recreates them correctly.
    pub(in crate::sim) locals: Vec<IrLocal>,
    pub(in crate::sim) pre_fns: Vec<IrPreFn>,
    pub(in crate::sim) body: Vec<IrStmt>,
    /// The frame's automatic variables in `vpiAutomatics` order: the
    /// return variable, the formals, then the body-scope locals in
    /// declaration order. Empty for a static subprogram and in models
    /// without the VPI catalog.
    pub(in crate::sim) vpi_automatics: Vec<IrVpiAutomatic>,
    /// The feed function of randomize problem `problem` (IEEE 1800-2009
    /// 18.6.1): a void method of the randomized object's class that feeds,
    /// solves and commits the problem for every call site that shares it.
    /// Its formals are [`IrFormal::rand_feed_formals`]: the index of the
    /// calling site in [`super::IrModel::rand_sites`], whose record holds
    /// the site's solver session and message text, and the status output.
    pub(in crate::sim) rand_feed: Option<usize>,
    /// The caller context of a feed lowered in its caller's scope (an
    /// inline-constraint call); `None` for a feed shared by the calls of a
    /// class and selection, which is a method of the randomized class.
    pub(in crate::sim) caller_frame: Option<IrCallerFrame>,
}

impl IrFunc {
    /// Create a function/task staging value. Formal/local constructors check
    /// widths; the containing model checks body and call references.
    pub fn new(
        c_name: String,
        ret: Option<IrType>,
        formals: Vec<IrFormal>,
        locals: Vec<IrLocal>,
        pre_fns: Vec<IrPreFn>,
        body: Vec<IrStmt>,
    ) -> Self {
        let is_task = ret.is_none();
        Self {
            origin: crate::sim::semantic::Origin::Synthetic {
                reason: "constructed function".to_owned(),
            },
            c_name,
            inline_expanded: false,
            diagnostic_name: None,
            automatic: true,
            is_task,
            return_default: None,
            return_signal: None,
            ret_chandle: false,
            ret_string: false,
            ret,
            dpi: None,
            dpi_export: None,
            receiver_class: None,
            virtual_slot: None,
            formals,
            bound_native_refs: Vec::new(),
            callback_private_formal_copies: Vec::new(),
            callback_return_independent: false,
            locals,
            pre_fns,
            body,
            vpi_automatics: Vec::new(),
            rand_feed: None,
            caller_frame: None,
        }
    }

    pub fn origin(&self) -> &crate::sim::semantic::Origin {
        &self.origin
    }

    /// The all-X return initializer used by the recursion guard
    /// (`sv4_x(w, s)`), empty for void functions/tasks.
    pub fn ret_x(&self) -> String {
        match self.ret {
            Some(IrType::Packed {
                width,
                signed,
                two_state,
            }) => {
                if two_state {
                    format!("sv4_from_u64(0, {width}, {})", signed as u8)
                } else {
                    format!("sv4_x({width}, {})", signed as u8)
                }
            }
            Some(IrType::Real { .. }) => "0.0".to_string(),
            None => String::new(),
        }
    }

    pub fn c_name(&self) -> &str {
        &self.c_name
    }
    /// Source function label for runtime diagnostics and coroutine metadata.
    /// Functions without source provenance use an unnamed label, never a C symbol.
    pub fn diagnostic_name(&self) -> &str {
        self.diagnostic_name
            .as_deref()
            .unwrap_or("unnamed function")
    }
    /// Whether the definition is only a template that every call reaches
    /// through a specialization.
    pub fn is_inline_expanded(&self) -> bool {
        self.inline_expanded
    }
    pub fn is_automatic(&self) -> bool {
        self.automatic
    }
    pub fn is_task(&self) -> bool {
        self.is_task
    }
    pub fn ret(&self) -> Option<IrType> {
        self.ret
    }
    pub fn dpi_import(&self) -> Option<&IrDpiImport> {
        self.dpi.as_ref()
    }
    pub fn dpi_export(&self) -> Option<&IrDpiExport> {
        self.dpi_export.as_ref()
    }
    pub fn formals(&self) -> &[IrFormal] {
        &self.formals
    }
    pub fn locals(&self) -> &[IrLocal] {
        &self.locals
    }
    pub fn pre_fns(&self) -> &[IrPreFn] {
        &self.pre_fns
    }
    pub fn body(&self) -> &[IrStmt] {
        &self.body
    }
}
