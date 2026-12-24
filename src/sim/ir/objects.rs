//! Non-integral storage and expressions, kept distinct from packed vectors.

use super::{IrCallArg, IrEnumMember, IrEventRef, IrExpr, IrPath};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// Non-integral scalar storage categories, independent of the packed backend.
pub enum IrObjectType {
    String,
    Chandle,
    /// A SystemVerilog semaphore object.  The C representation is an opaque
    /// runtime pointer, but keeping a distinct IR type prevents accidental
    /// treatment as an ordinary user chandle during lowering and cleanup.
    Semaphore,
    /// Stable SystemVerilog `process` class handle. The pointed-to identity
    /// remains valid after coroutine completion until all copies release it.
    Process,
}

/// Nominal SystemVerilog class layout. Handles point to a common runtime object
/// header; fields are individually typed slots in declaration order. The same
/// validated layout drives both optimized and unoptimized emission.
#[derive(Clone, Debug, PartialEq)]
pub struct IrClass {
    pub(in crate::sim) c_name: String,
    /// Base class layout index, if this is a derived class. Fields flatten the
    /// base prefix in declaration order; no unrelated C struct alias is used.
    pub(in crate::sim) base: Option<usize>,
    pub(in crate::sim) fields: Vec<IrClassField>,
    /// Position of the class among keys of a class-indexed array (S07-D9),
    /// from 1. 0 in a model with no such array, whose C keeps its one
    /// `llg_gc_type_t`.
    pub(in crate::sim) rank: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct IrClassField {
    pub(in crate::sim) c_name: String,
    pub(in crate::sim) ty: IrClassFieldType,
    /// Resizable container held by this instance property (index into
    /// [`super::IrModel::containers`]). The field slot holds the owned
    /// container storage, so `ty` is the opaque [`IrClassFieldType::Chandle`].
    pub(in crate::sim) container: Option<usize>,
    /// Native record value held by this instance property (index into
    /// [`super::IrModel::native_values`], SIM-011); `ty` is then the opaque
    /// [`IrClassFieldType::Chandle`] slot owning the value.
    pub(in crate::sim) native_value: Option<usize>,
    /// An `event` instance property (SV 15.5): `ty` is the opaque
    /// [`IrClassFieldType::Chandle`] slot holding the synchronization object
    /// the property refers to. Construction stores a fresh object, owned by
    /// the scheduler like an automatic event's, so copied handles stay valid.
    pub(in crate::sim) event: bool,
}

/// One packed or real member exposed by a virtual-interface view. The member
/// index is shared by every elaborated interface instance of the same
/// specialization; each instance supplies the concrete signal address at that
/// slot. A real member has width 0 and `double` storage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrVirtualInterfaceMember {
    pub(in crate::sim) name: String,
    pub(in crate::sim) width: u32,
    pub(in crate::sim) signed: bool,
    pub(in crate::sim) two_state: bool,
    pub(in crate::sim) real: bool,
    pub(in crate::sim) shortreal: bool,
}

/// One concrete interface instance reachable through a virtual-interface
/// handle. `members` and `methods` are indexed by their parent descriptor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrVirtualInterfaceInstance {
    pub(in crate::sim) c_name: String,
    /// The VPI catalog key of the interface instance, which a virtual
    /// interface property of a class names (`vpiActual`, 37.27 detail 7).
    pub(in crate::sim) path: String,
    pub(in crate::sim) members: Vec<Option<usize>>,
    pub(in crate::sim) methods: Vec<Option<usize>>,
    /// The [`IrModel::events`] index of each clocking-block event the
    /// descriptor exposes, by `IrVirtualInterface::events` slot.
    pub(in crate::sim) events: Vec<Option<usize>>,
    /// The instance, among the instances of the slot's descriptor, of each
    /// nested interface instance the descriptor exposes, by
    /// `IrVirtualInterface::nested` slot.
    pub(in crate::sim) nested: Vec<Option<usize>>,
    /// The storage of each unpacked member the descriptor exposes, by
    /// `IrVirtualInterface::storage` slot.
    pub(in crate::sim) storage: Vec<Option<IrInterfaceStorage>>,
}

/// The storage of an unpacked member of an interface instance (an array of
/// any kind, a queue, a dynamic or associative array, or a fixed view of
/// strings or records): model storage of the same shape in every instance a
/// descriptor can bind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IrInterfaceStorage {
    /// An index into [`super::IrModel::arrays`].
    Array(usize),
    /// An index into [`super::IrModel::containers`].
    Container(usize),
}

/// Bind the view `view` (an array marked `bound`, or an activation container) to the
/// storage of descriptor slot `slot` of the interface instance `handle` (SV 25.9). A
/// statement binds each view it uses once, before it runs (a timed blocking assignment
/// rebinds its target's views after the control), and an expression evaluated more
/// than once binds before each evaluation. A view of one use through a computed handle
/// that a call or assignment operator precedes is bound where that use starts, in an
/// `IrExprKind::Sequence` (decision VM-D1). A `refresh` view rebinds from the handle at
/// each use, so a use names the instance bound after the operands before it
/// (`v.a[f()]`). Binding never fails: a null handle leaves the view unbound, and each
/// use of it reports at `site` and ends the run (decision S99-D8).
#[derive(Clone, Debug, PartialEq)]
pub struct IrInterfaceBinding {
    pub(in crate::sim) view: IrInterfaceStorage,
    pub(in crate::sim) handle: IrChandleExpr,
    pub(in crate::sim) interface: usize,
    pub(in crate::sim) slot: usize,
    pub(in crate::sim) site: String,
    pub(in crate::sim) refresh: bool,
}

impl IrInterfaceBinding {
    /// Visit the expressions of the handle.
    pub(in crate::sim) fn expressions(&self, visit: &mut impl FnMut(&IrExpr)) {
        self.handle.expressions(visit);
    }

    pub(in crate::sim) fn expressions_mut(&mut self, visit: &mut impl FnMut(&mut IrExpr)) {
        self.handle.expressions_mut(visit);
    }
}

/// An interface instance declared inside the descriptor's interface (`tx`
/// in `interface top_if; tx_if tx(...); endinterface`), selected through a
/// handle as `v.tx` (SV 25.9). `interface` is the nested instance's own
/// descriptor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrVirtualInterfaceNested {
    pub(in crate::sim) name: String,
    pub(in crate::sim) interface: usize,
}

/// One interface method dispatch entry. The first function is the signature
/// representative used by call lowering; each instance entry identifies the
/// concrete implementation invoked by the generated dispatcher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrVirtualInterfaceMethod {
    pub(in crate::sim) name: String,
    pub(in crate::sim) function: usize,
    pub(in crate::sim) instances: Vec<Option<usize>>,
}

/// Owned runtime metadata for virtual-interface member and method dispatch.
/// Handles use the existing opaque-pointer ABI; this descriptor keeps the
/// target table in the execution IR so optimizer variants share it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrVirtualInterface {
    pub(in crate::sim) identity: String,
    pub(in crate::sim) members: Vec<IrVirtualInterfaceMember>,
    pub(in crate::sim) instances: Vec<IrVirtualInterfaceInstance>,
    pub(in crate::sim) methods: Vec<IrVirtualInterfaceMethod>,
    /// Names of the clocking blocks and named events used through a handle
    /// (`@(vif.cb)`, `-> vif.e`, SV 14.13, 25.9). A slot is added only when an
    /// operation names the event, so other descriptors are unchanged.
    pub(in crate::sim) events: Vec<String>,
    /// The nested interface instances selected through a handle
    /// (`v.tx`, `v.tx.x`). A slot is added only when a selection names
    /// one, so descriptors without such selections are unchanged.
    pub(in crate::sim) nested: Vec<IrVirtualInterfaceNested>,
    /// Names of the unpacked members used through a handle (`v.a`,
    /// `v.q.size()`, `v.a[i]`). A slot is added only when a use names the
    /// member, so descriptors without such uses keep their layout.
    pub(in crate::sim) storage: Vec<String>,
    /// For a descriptor without instances, storage of each slot shaped from
    /// the member's declaration: the shape the views of its bindings take,
    /// and what a use that cannot leave reads while a null handle ends the
    /// run. No handle of the descriptor binds it.
    pub(in crate::sim) templates: Vec<IrInterfaceStorage>,
}

impl IrVirtualInterface {
    /// The storage that gives slot `slot` its shape: an instance's, else
    /// the template of a descriptor without instances.
    pub(in crate::sim) fn slot_storage(&self, slot: usize) -> Option<IrInterfaceStorage> {
        match self.instances.first() {
            Some(instance) => instance.storage.get(slot).copied().flatten(),
            None => self.templates.get(slot).copied(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrClassFieldType {
    Packed {
        width: u32,
        signed: bool,
        two_state: bool,
    },
    Real {
        shortreal: bool,
    },
    String,
    Chandle,
}

impl IrObjectType {
    /// Whether whole-object stores publish a one-bit change marker
    /// (`<name>_llg_dep`) that event controls and waits can depend on.
    /// Semaphore objects publish none.
    pub(crate) fn has_change_marker(self) -> bool {
        matches!(self, Self::String | Self::Chandle | Self::Process)
    }
}

#[derive(Clone, Debug, PartialEq)]
/// Persistent object storage. Strings default empty; chandles default null.
pub struct IrObject {
    /// Backend-safe unique storage identifier.
    pub c_name: String,
    pub ty: IrObjectType,
    /// String declaration initialization, evaluated before user processes.
    pub initial: Option<IrStringExpr>,
}

/// What the formatter needs for a format known only at run time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrRunTimeFormat {
    /// The `%l` text; lowering expands `%l` in a literal format.
    pub binding: String,
    /// One two-character default conversion (`%d`) per argument, for the
    /// arguments the format does not consume.
    pub defaults: String,
}

/// String expression results own their bytes; reading storage creates a copy.
#[derive(Clone, Debug, PartialEq)]
pub enum IrStringExpr {
    Literal(Vec<u8>),
    /// Snapshot of the current process/object random stream. The returned
    /// bytes are an owned, versioned state string consumed by set_randstate.
    RandomState,
    /// Snapshot of another process's random stream through its handle
    /// (`p.get_randstate()`, SV 18.14).
    ProcessRandState(Box<IrProcessExpr>),
    /// Snapshot of a class object's random stream (`h.get_randstate()`,
    /// SV 18.13.4); requires `IrRandomUse::objects`.
    ObjectRandState(Box<IrChandleExpr>),
    Read(usize),
    LocalRead(String),
    /// Read and clone a native string formal. The callee owns the returned
    /// value; the formal itself remains caller-owned for ref/output aliases.
    FormalRead(usize),
    /// Read and clone a string element from a generic dynamic array.
    ContainerGet {
        container: usize,
        index: Box<IrExpr>,
    },
    ContainerGetNested {
        container: usize,
        indices: Vec<IrExpr>,
    },
    AssociativeGet {
        container: usize,
        key: Box<IrStringExpr>,
    },
    /// Remove a queue endpoint and transfer its string to the result
    /// (`pop_front`/`pop_back`, SV 7.10.2.4-5). An empty queue yields "".
    QueuePop {
        container: usize,
        back: bool,
    },
    Call {
        receiver: Option<Box<IrChandleExpr>>,
        virtual_dispatch: bool,
        function: usize,
        args: Vec<IrExpr>,
        depth: super::IrDepth,
        /// See [`super::IrCallExpr::vpi_call`].
        vpi_call: Option<u32>,
    },
    /// Typed subroutine call used when at least one formal is a native string
    /// (or when an object-valued output/ref formal needs call-boundary
    /// ownership). Arguments use the same ABI order as [`IrCall`].
    TypedCall {
        receiver: Option<Box<IrChandleExpr>>,
        virtual_dispatch: bool,
        function: usize,
        args: Vec<super::IrCallArg>,
        depth: super::IrDepth,
        /// See [`super::IrCallExpr::vpi_call`].
        vpi_call: Option<u32>,
    },
    Concat(Vec<IrStringExpr>),
    Repeat(Box<IrStringExpr>, Box<IrExpr>),
    FromPacked(Box<IrExpr>),
    /// The bytes of a runtime-sized bit stream (SV 6.24.3 treats a string as
    /// a dynamic array of bytes). `exact` (a bit-stream cast) requires whole
    /// bytes; otherwise, an assignment or a whole unpack, the stream is
    /// left-aligned and zero-filled. Zero bytes are dropped (SV 6.16).
    BitStream {
        stream: Box<super::IrBitStream>,
        exact: bool,
    },
    /// Return the declaration name matching a runtime enum value.  The
    /// receiver and values remain typed packed expressions so optimizer
    /// traversal and capacity accounting see every dependency.
    EnumName {
        receiver: Box<IrExpr>,
        members: Vec<IrEnumMember>,
    },
    /// Format an owned string with the shared typed display formatter.  The
    /// format expression and every argument are evaluated in source order;
    /// the returned string owns its storage independently of all inputs.
    Format {
        format: Box<IrStringExpr>,
        args: Vec<IrDisplayArg>,
        scope: String,
        /// Set for a format known only at run time; a literal format is
        /// checked against its arguments and completed during lowering.
        run_time: Option<Box<IrRunTimeFormat>>,
        /// The calling scope's time unit, which `%t` reads its values in
        /// (21.3.3, 20.4.2); 0, the design precision, for a literal format
        /// without a `%t` conversion (including `%p` templates), whose text
        /// does not depend on it.
        time_unit_fs: u64,
    },
    Case(Box<IrStringExpr>, bool),
    Substr(Box<IrStringExpr>, Box<IrExpr>, Box<IrExpr>),
    /// `%p`/`%0p` text of one typed value (SV 21.2.1.7).
    Pattern(Box<super::IrPattern>),
    /// Conditional operator with a string result (SV 11.4.11). A known
    /// predicate evaluates one arm; an ambiguous one evaluates both and
    /// yields their common value when they are equal, otherwise the empty
    /// string (the type's default-uninitialized value).
    Conditional {
        predicate: Box<IrExpr>,
        then: Box<IrStringExpr>,
        otherwise: Box<IrStringExpr>,
    },
    /// A string coverage option (`option.name`, `option.comment`,
    /// `type_option.comment`, 19.7).
    CoverageText(Box<super::IrCoverageTextQuery>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum IrStringInsideItem {
    Value(IrStringExpr),
    /// Every string an array stores below its dimensions.
    Array(super::IrInsideArray),
    Range {
        low: IrStringExpr,
        high: IrStringExpr,
    },
}

/// One typed argument of a display-family task.
///
/// Display values stay in their native representation until the runtime
/// formatter consumes them. In particular, strings are not converted through
/// packed bits and real values are not passed through a variadic C call.
#[derive(Clone, Debug, PartialEq)]
pub enum IrDisplayArg {
    Packed(IrExpr),
    Real(IrExpr),
    String(IrStringExpr),
    /// A net strength view read for `%v`: eight two-state bits per net bit,
    /// in the `llg_net_t.strength` encoding.
    Strength(IrExpr),
    /// Conversion text rendered before formatting (a `%p` pattern), printed
    /// verbatim by its conversion.
    Text(IrStringExpr),
}

impl IrDisplayArg {
    pub(in crate::sim) fn validate(
        &self,
        model: &super::CheckedModel<'_>,
        string_return: Option<bool>,
        path: IrPath<'_>,
    ) -> Result<(), super::IrValidationError> {
        match self {
            Self::Packed(value) => {
                if value.is_real() {
                    return Err(super::IrValidationError::new(
                        path,
                        "display packed argument cannot be real",
                    ));
                }
                let _ = (model, path);
                Ok(())
            }
            Self::Strength(value) => {
                if value.is_real() || value.width == 0 || value.width % 8 != 0 {
                    return Err(super::IrValidationError::new(
                        path,
                        "display strength argument needs eight packed bits per net bit",
                    ));
                }
                Ok(())
            }
            Self::Real(value) => {
                if !value.is_real() {
                    return Err(super::IrValidationError::new(
                        path,
                        "display real argument is not real",
                    ));
                }
                let _ = (model, path);
                Ok(())
            }
            Self::String(value) | Self::Text(value) => value.validate(model, string_return),
        }
    }

    pub(in crate::sim) fn expressions(&self, visit: &mut impl FnMut(&IrExpr)) {
        match self {
            Self::Packed(value) | Self::Real(value) | Self::Strength(value) => visit(value),
            Self::String(value) | Self::Text(value) => value.expressions(visit),
        }
    }

    pub(in crate::sim) fn expressions_mut(&mut self, visit: &mut impl FnMut(&mut IrExpr)) {
        match self {
            Self::Packed(value) | Self::Real(value) | Self::Strength(value) => visit(value),
            Self::String(value) | Self::Text(value) => value.expressions_mut(visit),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
/// Native-pointer values; arithmetic and packed conversion are not represented.
pub enum IrChandleExpr {
    Null,
    /// Runtime-owned semaphore; its argument is evaluated by the emitter.
    SemaphoreNew(Box<IrExpr>),
    /// Model-owned allocation recipe. No C text or frontend pointers are stored.
    Construct(usize),
    /// Shallow copy `new h` (SV 8.11): a new object of class layout `class`
    /// whose fields are copied from the object `source` names (an object of
    /// `class` or a class derived from it). Constructors and property
    /// initializers do not run.
    CopyClass {
        class: usize,
        source: Box<IrChandleExpr>,
    },
    /// Address of a validated, concrete virtual-interface instance.
    InterfaceInstance {
        interface: usize,
        instance: usize,
    },
    /// The nested interface instance in `slot` of descriptor `interface`
    /// of the instance `handle` binds (`v.tx`, SV 25.9). A null or
    /// mismatched handle is a run-time error reported at `site`.
    VirtualInterfaceNested {
        handle: Box<IrChandleExpr>,
        interface: usize,
        slot: usize,
        site: String,
    },
    /// Legacy fragment retained for explicit rejection. New allocation and
    /// member lowering use typed recipes, never executable strings.
    Verbatim(String),
    Read(usize),
    LocalRead(String),
    FormalRead(usize),
    /// Read a chandle element from a generic dynamic array.
    ContainerGet {
        container: usize,
        index: Box<IrExpr>,
    },
    ContainerGetNested {
        container: usize,
        indices: Vec<IrExpr>,
    },
    AssociativeGet {
        container: usize,
        key: Box<IrStringExpr>,
    },
    /// The event of one associative array entry, created with a new event
    /// when the entry is missing: an event control or trigger binds its
    /// element. `key` selects the string form, otherwise `index` is the key.
    EventEntry {
        container: usize,
        index: Option<Box<IrExpr>>,
        key: Option<Box<IrStringExpr>>,
    },
    /// Remove a queue endpoint and yield its handle (`pop_front`/
    /// `pop_back`). The identity moves out of the queue; the referenced
    /// object is not copied. An empty queue yields null.
    QueuePop {
        container: usize,
        back: bool,
    },
    /// A new runtime-owned list of nonblocking writes built at issue and
    /// queued later (`IrContainerStmt::NbaHoldOpen`, `NbaHoldRelease`). The
    /// handle names no object: the GC ignores it and traces the list instead.
    NbaHold,
    Call {
        receiver: Option<Box<IrChandleExpr>>,
        virtual_dispatch: bool,
        function: usize,
        /// Arguments are stored in the generated C parameter order.  The
        /// typed variants preserve packed arguments and pointer addresses
        /// without making a chandle look like an integer.
        args: Vec<IrCallArg>,
        depth: super::IrDepth,
        /// See [`super::IrCallExpr::vpi_call`].
        vpi_call: Option<u32>,
    },
    /// The class handle of a packed key value
    /// ([`IrObjectQuery::ClassKey`]).
    ClassFromKey(Box<IrExpr>),
    /// Conditional operator with a chandle result (SV 11.4.11). An
    /// ambiguous predicate evaluates both arms and yields their common
    /// pointer when they are equal, otherwise null.
    Conditional {
        predicate: Box<IrExpr>,
        then: Box<IrChandleExpr>,
        otherwise: Box<IrChandleExpr>,
    },
    /// The synchronization object an event handle refers to (null for a null
    /// handle). An event element of a container stores this identity, never
    /// a copy of the object.
    EventObject(Box<IrEventRef>),
    /// The synchronization object of an event that a wait starts on: a null
    /// event ends the simulation (decision S14-D8).
    WaitedEvent(Box<IrEventRef>),
    /// Borrowed address of native value `0`, used only as the root of an
    /// [`Self::ItemElement`] locator.
    NativeRoot(usize),
    /// Borrowed address of the element of the fixed array at `items` below
    /// `base` that the run-time `indices` select, one per dimension of the
    /// array, as the receiver of an `ElementItem` native access or the base
    /// of another locator. An invalid index resolves to a default scratch
    /// value of the element type (SV 7.4.6), so reads see the default and
    /// writes are dropped.
    ItemElement {
        base: Box<IrChandleExpr>,
        items: Vec<u32>,
        indices: Vec<IrExpr>,
        dimensions: Vec<(i32, i32)>,
    },
    /// Borrowed address of one element of descriptor-backed container
    /// storage, used only as the receiver of an `ElementItem` native access.
    /// A missing or invalid element resolves to a default scratch value; a
    /// `write` locator first creates a missing associative entry.
    ContainerElement {
        container: usize,
        indices: Vec<IrExpr>,
        key: Option<Box<IrStringExpr>>,
        write: bool,
    },
    /// A process handle stored into a process element of container storage.
    /// The element retains its own reference (see `LLG_VALUE_PROCESS`).
    Process(Box<IrProcessExpr>),
    /// A process handle stored into plain handle storage that keeps no
    /// reference count (class properties, non-input formals, function
    /// results, fork-shared slots). The handle is pinned: its identity stays
    /// valid until runtime cleanup, so no copy can observe a recycled one.
    PinnedProcess(Box<IrProcessExpr>),
    /// A mailbox handle (construction, read or null) stored into handle
    /// storage such as a mailbox array element. Construction allocates a
    /// runtime mailbox; reads share the existing one.
    Mailbox(Box<IrMailboxExpr>),
    /// The object registered as instance `inst` of randomize problem
    /// `problem` (a problem with units, SIM-030).
    RandInstance {
        problem: usize,
        inst: Box<IrExpr>,
    },
    /// A class handle used as a method-call receiver or to select a
    /// property (SV 8.4): null is a run-time error reported at `site`, what
    /// the check guards followed by the unit separator and its framed site
    /// (`Codegen::required_site`).
    Required {
        handle: Box<IrChandleExpr>,
        site: String,
    },
    /// A mailbox or semaphore handle (`object`) whose method is called: null
    /// is a run-time error reported at `site`, as of [`Self::Required`].
    RequiredSynchronization {
        handle: Box<IrChandleExpr>,
        object: IrSynchronization,
        site: String,
    },
}

/// The built-in class of a checked synchronization handle (SV 15.3, 15.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrSynchronization {
    Mailbox,
    Semaphore,
}

/// A process-class handle expression. Process identities are deliberately
/// distinct from chandles: they carry reference-counted lifecycle state and
/// are never converted to packed values or arbitrary native pointers.
#[derive(Clone, Debug, PartialEq)]
pub enum IrProcessExpr {
    Null,
    SelfHandle,
    Read(usize),
    LocalRead(String),
    FormalRead(usize),
    /// A process handle held by an element of container storage; the handle
    /// expression reads (or pops) that element. A read result is retained
    /// like any other process value.
    Handle(Box<IrChandleExpr>),
    /// A handle whose method is called: null is a run-time error reported at
    /// `site`, as of [`IrChandleExpr::Required`].
    Required {
        handle: Box<IrProcessExpr>,
        site: String,
    },
}

/// Element type retained by a mailbox constructor.  Mailbox messages carry
/// their own runtime tag as well, so untyped mailboxes can safely preserve
/// heterogeneous values while typed mailboxes reject incompatible calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrMailboxElement {
    Untyped,
    Packed {
        width: u32,
        signed: bool,
        two_state: bool,
    },
    Real {
        shortreal: bool,
    },
    String,
    Handle,
    /// An aggregate message type (record, unpacked array, queue or dynamic
    /// array) identified by its model-wide equivalence class (SIM-017).
    Value {
        type_id: u64,
    },
}

/// A value copied into a mailbox. Strings are lowered as owned expressions;
/// handle values retain pointer identity while packed values are copied by
/// value.
#[derive(Clone, Debug, PartialEq)]
pub enum IrMailboxValue {
    /// Canonical nominal identity of the expression's declared type, never
    /// the dynamic type of its handle value. Structural scalars need no tag.
    Typed {
        type_id: u64,
        value: Box<IrMailboxValue>,
    },
    Packed {
        value: IrExpr,
        two_state: bool,
    },
    Real {
        value: IrExpr,
        shortreal: bool,
    },
    String(IrStringExpr),
    /// A string literal: a message of its packed type that a string variable
    /// retrieves too (decision AB-O4).
    StringLiteral(IrExpr),
    Handle(IrChandleExpr),
    /// A deep copy of lexical native value `value`, an aggregate of the
    /// equivalence class `type_id` (SIM-017).
    Native {
        value: usize,
        type_id: u64,
    },
}

/// A writable mailbox destination. The address is complete C lvalue syntax
/// (for example `&G_x` or `o0`) and remains valid across a suspended call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IrMailboxTarget {
    /// Storage that stays valid for the whole wait and needs no change
    /// publication: a blocked `get`/`peek` writes it when `put` delivers
    /// the message, so a receiver killed before it runs has still received
    /// it (decision AB-O3). Other destinations are written when the receiver
    /// resumes.
    AtDelivery(Box<IrMailboxTarget>),
    Typed {
        type_id: u64,
        target: Box<IrMailboxTarget>,
    },
    Ref {
        addr: String,
    },
    Packed {
        addr: String,
        width: u32,
        signed: bool,
        two_state: bool,
    },
    Real {
        addr: String,
        shortreal: bool,
    },
    String {
        addr: String,
    },
    Handle {
        addr: String,
    },
    /// Lexical native value `value` receiving an aggregate message of the
    /// equivalence class `type_id`; the lowering copies it to the source
    /// destination afterwards (SIM-017).
    Native {
        value: usize,
        type_id: u64,
    },
}

/// Mailbox handle expressions used by assignments and identity comparisons.
#[derive(Clone, Debug, PartialEq)]
pub enum IrMailboxExpr {
    Null,
    Read(IrChandleExpr),
    New {
        bound: IrExpr,
        element: IrMailboxElement,
    },
}

/// A random-stream method of a process handle (SV 18.14).
#[derive(Clone, Debug, PartialEq)]
pub enum IrProcessRandom {
    /// `srandom(seed)`: a 32-bit seed.
    Seed(IrExpr),
    /// `set_randstate(state)`: a state string from `get_randstate`.
    SetState(IrStringExpr),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrProcessControl {
    Kill,
    Suspend,
    Resume,
}

/// Queries produce packed or real values, never integer encodings of objects.
#[derive(Clone, Debug, PartialEq)]
pub enum IrObjectQuery {
    /// A typed opaque activation capture. Legal only in opaque capture slots.
    HandleCapture(IrChandleExpr),
    /// A typed event handle initializer. Legal only in event capture slots.
    EventCapture(IrEventRef),
    /// A string value copied into an owned string capture slot (deferred
    /// assertion action arguments, SV 16.4). Legal only in such slots.
    StringCapture(IrStringExpr),
    /// Number of triggers of a synchronization object in this run (64-bit
    /// unsigned two-state; 0 of null). A process that evaluates an event
    /// control itself compares counts to learn whether the event fired while
    /// it was suspended on a list that also names value sources.
    EventTriggerCount(IrChandleExpr),
    StringLen(IrStringExpr),
    StringGetc(IrStringExpr, Box<IrExpr>),
    StringCompare(IrStringExpr, IrStringExpr, bool),
    StringInside {
        value: IrStringExpr,
        items: Vec<IrStringInsideItem>,
    },
    StringAtoi(IrStringExpr, u32),
    StringAtoreal(IrStringExpr),
    StringPacked(IrStringExpr),
    /// 64-bit digest of the text: an event control on a string expression
    /// compares it where other expressions compare their value.
    StringDigest(IrStringExpr),
    ChandleEq(IrChandleExpr, IrChandleExpr),
    /// Whether an array of handles stores the handle (SV 11.4.13).
    HandleInside {
        handle: IrChandleExpr,
        array: super::IrInsideArray,
    },
    /// A class handle or chandle as an unsigned 64-bit two-state associative key
    /// ([`super::IrAssocKey::Handle`]).
    ClassKey(IrChandleExpr),
    SemaphoreTryGet(IrChandleExpr, IrExpr),
    MailboxNum(IrChandleExpr),
    MailboxTryPut {
        mailbox: IrChandleExpr,
        value: IrMailboxValue,
    },
    MailboxTryGet {
        mailbox: IrChandleExpr,
        target: IrMailboxTarget,
        peek: bool,
    },
    MailboxEq(IrMailboxExpr, IrMailboxExpr),
    ProcessEq(IrProcessExpr, IrProcessExpr),
    ProcessStatus(IrProcessExpr),
    ArrayQuery(IrArrayQuery),
    /// The concrete instance a virtual-interface handle of descriptor
    /// `interface` is bound to, as an unsigned 32-bit index into that
    /// descriptor's instances. A null or mismatched handle reports a runtime
    /// access failure at `site` and yields no valid index.
    VirtualInterfaceInstance {
        handle: IrChandleExpr,
        interface: usize,
        site: String,
    },
    /// A real coverage percentage (IEEE 1800-2009 19.8, 19.9).
    Coverage(Box<super::IrCoverageQuery>),
}

#[derive(Clone, Debug, PartialEq)]
/// Object mutations and output. String values are copied, not storage aliases.
pub enum IrObjectStmt {
    /// Stop the run when a static initializer is executing: this statement
    /// would schedule work after its function returns (SV 13.4.4).
    StaticEffectCheck {
        what: String,
        location: String,
        subroutine: String,
    },
    StringPrint(IrStringExpr),
    StringAssign(usize, IrStringExpr),
    StringAssignLocal(String, IrStringExpr),
    StringPutc(usize, IrExpr, IrExpr),
    StringItoa(usize, IrExpr, u32),
    StringRealtoa(usize, IrExpr),
    StringPutcLocal(String, IrExpr, IrExpr),
    StringItoaLocal(String, IrExpr, u32),
    StringRealtoaLocal(String, IrExpr),
    /// Declare an automatic native chandle local at the source declaration.
    ChandleDeclareLocal(String, Option<IrChandleExpr>),
    /// Declare an automatic handle local (chandle, class, semaphore or
    /// mailbox handle) that fork branches share: the handle lives in an
    /// opaque slot of a reference-counted activation frame (SIM-010).
    ChandleDeclareShared(String, Option<IrChandleExpr>),
    ChandleAssign(usize, IrChandleExpr),
    ChandleAssignLocal(String, IrChandleExpr),
    SemaphorePut(IrChandleExpr, IrExpr),
    SemaphoreGet(IrChandleExpr, IrExpr),
    MailboxAssign(usize, IrMailboxExpr),
    MailboxAssignLocal(String, IrMailboxExpr),
    MailboxPut(usize, IrChandleExpr, IrMailboxValue, bool),
    MailboxPutLocal(String, IrChandleExpr, IrMailboxValue, bool),
    MailboxTryPut(usize, IrChandleExpr, IrMailboxValue),
    MailboxTryPutLocal(String, IrChandleExpr, IrMailboxValue),
    MailboxGet(usize, IrChandleExpr, IrMailboxTarget, bool),
    MailboxGetLocal(String, IrChandleExpr, IrMailboxTarget, bool),
    MailboxTryGet(usize, IrChandleExpr, IrMailboxTarget, bool),
    MailboxTryGetLocal(String, IrChandleExpr, IrMailboxTarget, bool),
    /// Declare an automatic process handle local. The optional initializer is
    /// restricted to `null` or `process::self()` by lowering.
    ProcessDeclareLocal(String, Option<IrProcessExpr>),
    ProcessAssign(usize, IrProcessExpr),
    ProcessAssignLocal(String, IrProcessExpr),
    ProcessControl {
        op: IrProcessControl,
        target: IrProcessExpr,
    },
    ProcessAwait(IrProcessExpr),
    /// Seed or restore the random stream of the process `target` names.
    ProcessRandom {
        target: IrProcessExpr,
        op: IrProcessRandom,
    },
    /// Seed or restore the random stream of the class object `target`
    /// (`srandom`/`set_randstate`, SV 18.13); requires `IrRandomUse::objects`.
    ObjectRandom {
        target: IrChandleExpr,
        op: IrProcessRandom,
    },
}

impl IrStringExpr {
    pub(in crate::sim) fn validate(
        &self,
        model: &super::CheckedModel<'_>,
        string_return: Option<bool>,
    ) -> Result<(), super::IrValidationError> {
        if let Self::Format {
            format,
            args,
            scope,
            ..
        } = self
        {
            if scope.is_empty() {
                return Err(super::IrValidationError::new(
                    "string format",
                    "format scope must not be empty",
                ));
            }
            format.validate(model, string_return)?;
            for arg in args {
                arg.validate(model, string_return, format_args!("string format argument"))?;
            }
            return Ok(());
        }
        if self.has_real_operand() {
            return Err(super::IrValidationError::new(
                "string",
                "string operation requires packed integral operands",
            ));
        }
        match self {
            Self::LocalRead(name) if name == "_ret" && string_return != Some(true) => {
                Err(super::IrValidationError::new(
                    "string local",
                    "string return storage requires its function context",
                ))
            }
            Self::LocalRead(name) if !name.is_empty() => Ok(()),
            Self::FormalRead(_) => Ok(()),
            Self::Call {
                function,
                args,
                depth,
                receiver,
                ..
            } => {
                if depth.func_base && string_return.is_none() {
                    return Err(super::IrValidationError::new(
                        "string call",
                        "function-relative call depth outside a function",
                    ));
                }
                let callee = model.funcs.get(*function).ok_or_else(|| {
                    super::IrValidationError::new("string call", "function index is out of bounds")
                })?;
                if callee.receiver_class.is_some() != receiver.is_some() {
                    return Err(super::IrValidationError::new(
                        "object call",
                        "receiver does not match callee ABI",
                    ));
                }
                if let Some(receiver) = receiver {
                    receiver.validate_shape(model, string_return.map(|_| false))?;
                }
                if !callee.ret_string
                    || callee.formals.len() != args.len()
                    || callee
                        .formals
                        .iter()
                        .any(|formal| formal.is_out || formal.chandle)
                {
                    return Err(super::IrValidationError::new(
                        "string call",
                        "callee must return string and have only packed input formals",
                    ));
                }
                if args
                    .iter()
                    .zip(&callee.formals)
                    .any(|(arg, formal)| arg.width != formal.width || arg.signed != formal.signed)
                {
                    return Err(super::IrValidationError::new(
                        "string call",
                        "input argument type disagrees with its formal",
                    ));
                }
                Ok(())
            }
            Self::TypedCall {
                function,
                args,
                depth,
                receiver,
                ..
            } => {
                if depth.func_base && string_return.is_none() {
                    return Err(super::IrValidationError::new(
                        "string call",
                        "function-relative call depth outside a function",
                    ));
                }
                let callee = model.funcs.get(*function).ok_or_else(|| {
                    super::IrValidationError::new("string call", "function index is out of bounds")
                })?;
                if callee.receiver_class.is_some() != receiver.is_some() {
                    return Err(super::IrValidationError::new(
                        "object call",
                        "receiver does not match callee ABI",
                    ));
                }
                if let Some(receiver) = receiver {
                    receiver.validate_shape(model, string_return.map(|_| false))?;
                }
                if !callee.ret_string || callee.formals.len() != args.len() {
                    return Err(super::IrValidationError::new(
                        "string call",
                        "typed string call target has an incompatible signature",
                    ));
                }
                Ok(())
            }
            Self::Read(index) => object_type(model, *index, IrObjectType::String),
            Self::Conditional {
                predicate,
                then,
                otherwise,
            } => {
                if predicate.is_real() {
                    return Err(super::IrValidationError::new(
                        "string conditional",
                        "predicate must be integral",
                    ));
                }
                then.validate(model, string_return)?;
                otherwise.validate(model, string_return)
            }
            Self::ContainerGet { container, index } => {
                let Some(container) = model.container(*container) else {
                    return Err(super::IrValidationError::new(
                        "string",
                        "container index is out of bounds",
                    ));
                };
                if !container.element.is_string() || index.is_real() {
                    return Err(super::IrValidationError::new(
                        "string",
                        "string container read requires a string element and integral index",
                    ));
                }
                if matches!(
                    container.kind,
                    super::containers::IrContainerKind::Associative {
                        key: super::containers::IrAssocKey::String
                    }
                ) {
                    return Err(super::IrValidationError::new(
                        "string",
                        "string container read of a string-keyed array requires its key",
                    ));
                }
                Ok(())
            }
            Self::ContainerGetNested { container, indices } => {
                let Some(container) = model.container(*container) else {
                    return Err(super::IrValidationError::new(
                        "string",
                        "container index is out of bounds",
                    ));
                };
                if indices.is_empty()
                    || indices.iter().any(IrExpr::is_real)
                    || !super::containers::nested_string_element(container, indices.len())
                {
                    return Err(super::IrValidationError::new(
                        "string",
                        "nested string container read has an invalid index path",
                    ));
                }
                // An integral-keyed associative array is read by its key
                // path like a packed nested element; a string key has no
                // index path.
                if matches!(
                    container.kind,
                    super::containers::IrContainerKind::Associative {
                        key: super::containers::IrAssocKey::String
                    }
                ) {
                    return Err(super::IrValidationError::new(
                        "string",
                        "nested string container read requires a dynamic array, a queue or \
                         an integral-keyed associative array",
                    ));
                }
                Ok(())
            }
            Self::QueuePop { container, .. } => {
                if !model.container(*container).is_some_and(|container| {
                    container.element.is_string()
                        && matches!(
                            container.kind,
                            super::containers::IrContainerKind::Queue { .. }
                        )
                }) {
                    return Err(super::IrValidationError::new(
                        "string",
                        "string queue pop requires a string queue",
                    ));
                }
                Ok(())
            }
            Self::AssociativeGet { container, key } => {
                let Some(container) = model.container(*container) else {
                    return Err(super::IrValidationError::new(
                        "string",
                        "container index is out of bounds",
                    ));
                };
                if !matches!(
                    container.kind,
                    super::containers::IrContainerKind::Associative {
                        key: super::containers::IrAssocKey::String
                    }
                ) || !container.element.is_string()
                {
                    return Err(super::IrValidationError::new(
                        "string",
                        "associative string read requires a string-keyed string array",
                    ));
                }
                key.validate(model, string_return)
            }
            Self::BitStream { stream, .. } => {
                if stream.unpack.is_some_and(|(slice, _)| slice == 0) {
                    return Err(super::IrValidationError::new(
                        "string",
                        "bit stream unpack slice size must be positive",
                    ));
                }
                stream.validate(model, string_return)
            }
            Self::Concat(parts) => parts
                .iter()
                .try_for_each(|part| part.validate(model, string_return)),
            Self::Repeat(value, _) | Self::Case(value, _) | Self::Substr(value, _, _) => {
                value.validate(model, string_return)
            }
            Self::EnumName { receiver, members } => {
                if receiver.is_real() || members.is_empty() {
                    return Err(super::IrValidationError::new(
                        "string",
                        "enum name requires a packed receiver and declared members",
                    ));
                }
                if members.iter().any(|member| {
                    member.name.is_empty()
                        || member.value.is_real()
                        || member.value.width != receiver.width
                        || member.value.signed != receiver.signed
                }) {
                    return Err(super::IrValidationError::new(
                        "string",
                        "enum name member type or name is invalid",
                    ));
                }
                Ok(())
            }
            // Formal indices are checked by the enclosing statement.
            Self::ProcessRandState(target) => target.validate_shape(model),
            Self::ObjectRandState(_) if !model.random.objects => {
                Err(super::IrValidationError::new(
                    "string",
                    "object random state requires object stream storage",
                ))
            }
            Self::Pattern(pattern) => pattern.validate(model, format_args!("string.pattern")),
            Self::CoverageText(query) => match query.as_ref() {
                super::IrCoverageTextQuery::Type { coverage_type, .. }
                    if *coverage_type >= model.coverage_types.len() =>
                {
                    Err(super::IrValidationError::new(
                        "coverage",
                        "type option read names an unknown covergroup type",
                    ))
                }
                _ => Ok(()),
            },
            _ => Ok(()),
        }
    }
    pub(in crate::sim) fn expressions(&self, visit: &mut impl FnMut(&IrExpr)) {
        self.visit_expressions(true, visit);
    }

    /// Whether an operand of this string operation is real. A format takes
    /// real arguments; the parts of a concatenation and the arms of a
    /// conditional are validated as operations of their own.
    fn has_real_operand(&self) -> bool {
        match self {
            Self::Format { .. } | Self::Concat(_) | Self::Conditional { .. } => false,
            _ => {
                let mut real = false;
                self.visit_expressions(false, &mut |expr| real |= expr.is_real());
                real
            }
        }
    }

    /// Visit every packed or real operand; `typed_call_args` includes the
    /// arguments of typed calls, which may legitimately be real or carry
    /// native leaves and so are not string-operation operands.
    fn visit_expressions(&self, typed_call_args: bool, visit: &mut impl FnMut(&IrExpr)) {
        crate::work::count(crate::work::Work::StringOperands, 1);
        match self {
            Self::Literal(_)
            | Self::RandomState
            | Self::Read(_)
            | Self::LocalRead(_)
            | Self::FormalRead(_)
            | Self::QueuePop { .. } => {}
            Self::ProcessRandState(target) => target.expressions(visit),
            Self::ObjectRandState(target) => target.expressions(visit),
            Self::ContainerGet { index, .. } => visit(index),
            Self::ContainerGetNested { indices, .. } => indices.iter().for_each(visit),
            Self::AssociativeGet { key, .. } => key.expressions(visit),
            Self::Call { args, receiver, .. } => {
                if let Some(receiver) = receiver {
                    receiver.expressions(visit);
                }
                args.iter().for_each(visit);
            }
            Self::TypedCall { args, receiver, .. } => {
                if let Some(receiver) = receiver {
                    receiver.expressions(visit);
                }
                if typed_call_args {
                    for arg in args {
                        arg.expressions(visit);
                    }
                }
            }
            Self::Concat(parts) => {
                for part in parts {
                    part.visit_expressions(typed_call_args, visit);
                }
            }
            Self::Repeat(value, count) => {
                value.visit_expressions(typed_call_args, visit);
                visit(count);
            }
            Self::FromPacked(value) => visit(value),
            Self::BitStream { stream, .. } => stream.expressions(visit),
            Self::EnumName { receiver, members } => {
                visit(receiver);
                for member in members {
                    visit(&member.value);
                }
            }
            Self::Format { format, args, .. } => {
                format.expressions(visit);
                for arg in args {
                    arg.expressions(visit);
                }
            }
            Self::Pattern(pattern) => pattern.expressions(visit),
            Self::Case(value, _) => value.visit_expressions(typed_call_args, visit),
            Self::Substr(value, first, last) => {
                value.visit_expressions(typed_call_args, visit);
                visit(first);
                visit(last);
            }
            Self::Conditional {
                predicate,
                then,
                otherwise,
            } => {
                visit(predicate);
                then.visit_expressions(typed_call_args, visit);
                otherwise.visit_expressions(typed_call_args, visit);
            }
            Self::CoverageText(query) => {
                if let Some(record) = query.chandle() {
                    record.expressions(visit);
                }
            }
        }
    }
    pub(in crate::sim) fn expressions_mut(&mut self, visit: &mut impl FnMut(&mut IrExpr)) {
        match self {
            Self::Literal(_)
            | Self::RandomState
            | Self::Read(_)
            | Self::LocalRead(_)
            | Self::FormalRead(_)
            | Self::QueuePop { .. } => {}
            Self::ProcessRandState(target) => target.expressions_mut(visit),
            Self::ObjectRandState(target) => target.expressions_mut(visit),
            Self::ContainerGet { index, .. } => visit(index),
            Self::ContainerGetNested { indices, .. } => indices.iter_mut().for_each(visit),
            Self::AssociativeGet { key, .. } => key.expressions_mut(visit),
            Self::Call { args, receiver, .. } => {
                if let Some(receiver) = receiver {
                    receiver.expressions_mut(visit);
                }
                args.iter_mut().for_each(visit);
            }
            Self::TypedCall { args, receiver, .. } => {
                if let Some(receiver) = receiver {
                    receiver.expressions_mut(visit);
                }
                for arg in args {
                    arg.expressions_mut(visit);
                }
            }
            Self::Concat(parts) => {
                for part in parts {
                    part.expressions_mut(visit);
                }
            }
            Self::Repeat(value, count) => {
                value.expressions_mut(visit);
                visit(count);
            }
            Self::FromPacked(value) => visit(value),
            Self::BitStream { stream, .. } => stream.expressions_mut(visit),
            Self::EnumName { receiver, members } => {
                visit(receiver);
                for member in members {
                    visit(&mut member.value);
                }
            }
            Self::Format { format, args, .. } => {
                format.expressions_mut(visit);
                for arg in args {
                    arg.expressions_mut(visit);
                }
            }
            Self::Pattern(pattern) => pattern.expressions_mut(visit),
            Self::Case(value, _) => value.expressions_mut(visit),
            Self::Substr(value, first, last) => {
                value.expressions_mut(visit);
                visit(first);
                visit(last);
            }
            Self::Conditional {
                predicate,
                then,
                otherwise,
            } => {
                visit(predicate);
                then.expressions_mut(visit);
                otherwise.expressions_mut(visit);
            }
            Self::CoverageText(query) => {
                if let Some(record) = query.chandle_mut() {
                    record.expressions_mut(visit);
                }
            }
        }
    }
}

/// One declared dimension. `None` denotes a runtime-sized dimension (dynamic
/// array, queue, associative array, or string); fixed bounds are retained as
/// signed source values so direction and negative ranges remain observable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IrArrayDimension {
    pub left: Option<i128>,
    pub right: Option<i128>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrArrayQueryKind {
    Left,
    Right,
    Low,
    High,
    Increment,
    Size,
}

#[derive(Clone, Debug, PartialEq)]
pub enum IrArrayQueryTarget {
    Static {
        dimensions: Vec<IrArrayDimension>,
    },
    Container {
        container: usize,
        dimensions: Vec<IrArrayDimension>,
    },
    String {
        value: IrStringExpr,
        dimensions: Vec<IrArrayDimension>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct IrArrayQuery {
    pub kind: IrArrayQueryKind,
    pub target: IrArrayQueryTarget,
    /// None means the LRM default dimension of one.
    pub dimension: Option<Box<IrExpr>>,
}

impl IrArrayQuery {
    pub(in crate::sim) fn result_type(&self, model: &super::IrModel) -> (u32, bool) {
        if self.kind == IrArrayQueryKind::Increment {
            return (32, true);
        }
        if let IrArrayQueryTarget::Container { container, .. } = &self.target {
            if let Some(container) = model.containers.get(*container) {
                if let super::IrContainerKind::Associative {
                    key: super::IrAssocKey::Integral { width, signed, .. },
                } = &container.kind
                {
                    return (*width, *signed);
                }
            }
        }
        (32, true)
    }

    fn dimensions(&self) -> &[IrArrayDimension] {
        match &self.target {
            IrArrayQueryTarget::Static { dimensions }
            | IrArrayQueryTarget::Container { dimensions, .. }
            | IrArrayQueryTarget::String { dimensions, .. } => dimensions,
        }
    }

    pub(in crate::sim) fn validate(
        &self,
        model: &super::CheckedModel<'_>,
        string_return: Option<bool>,
    ) -> Result<(), super::IrValidationError> {
        if self.dimensions().is_empty() {
            return Err(super::IrValidationError::new(
                "array query",
                "query target has no dimensions",
            ));
        }
        if self
            .dimension
            .as_ref()
            .is_some_and(|dimension| dimension.is_real())
        {
            return Err(super::IrValidationError::new(
                "array query",
                "dimension selector must be integral",
            ));
        }
        match &self.target {
            IrArrayQueryTarget::Static { .. } => Ok(()),
            IrArrayQueryTarget::Container { container, .. } => {
                if model.container(*container).is_none() {
                    return Err(super::IrValidationError::new(
                        "array query",
                        "container index is out of bounds",
                    ));
                }
                Ok(())
            }
            IrArrayQueryTarget::String { value, .. } => value.validate(model, string_return),
        }
    }

    pub(in crate::sim) fn expressions(&self, visit: &mut impl FnMut(&IrExpr)) {
        if let Some(dimension) = &self.dimension {
            visit(dimension);
        }
        if let IrArrayQueryTarget::String { value, .. } = &self.target {
            value.expressions(visit);
        }
    }

    pub(in crate::sim) fn expressions_mut(&mut self, visit: &mut impl FnMut(&mut IrExpr)) {
        if let Some(dimension) = &mut self.dimension {
            visit(dimension);
        }
        if let IrArrayQueryTarget::String { value, .. } = &mut self.target {
            value.expressions_mut(visit);
        }
    }
}

impl IrProcessExpr {
    pub(in crate::sim) fn validate(
        &self,
        model: &super::CheckedModel<'_>,
        formals: &[super::IrFormal],
    ) -> Result<(), super::IrValidationError> {
        match self {
            Self::Null | Self::SelfHandle => Ok(()),
            Self::Read(index) => object_type(model, *index, IrObjectType::Process),
            Self::LocalRead(name) if !name.is_empty() => Ok(()),
            Self::LocalRead(_) => Err(super::IrValidationError::new(
                "process local",
                "local name must not be empty",
            )),
            Self::FormalRead(index) if *index < formals.len() => Ok(()),
            Self::FormalRead(_) => Err(super::IrValidationError::new(
                "process formal",
                "formal index is out of bounds",
            )),
            Self::Handle(handle) => handle.validate(model, formals, None),
            Self::Required { handle, .. } => handle.validate(model, formals),
        }
    }

    /// Validate everything except formal indices, for contexts that do not
    /// carry the enclosing function's formals.
    pub(in crate::sim) fn validate_shape(
        &self,
        model: &super::CheckedModel<'_>,
    ) -> Result<(), super::IrValidationError> {
        match self {
            Self::FormalRead(_) => Ok(()),
            Self::Handle(handle) if matches!(**handle, IrChandleExpr::FormalRead(_)) => Ok(()),
            Self::Required { handle, .. } => handle.validate_shape(model),
            _ => self.validate(model, &[]),
        }
    }

    pub(in crate::sim) fn expressions(&self, visit: &mut impl FnMut(&IrExpr)) {
        match self {
            Self::Handle(handle) => handle.expressions(visit),
            Self::Required { handle, .. } => handle.expressions(visit),
            _ => {}
        }
    }

    pub(in crate::sim) fn expressions_mut(&mut self, visit: &mut impl FnMut(&mut IrExpr)) {
        match self {
            Self::Handle(handle) => handle.expressions_mut(visit),
            Self::Required { handle, .. } => handle.expressions_mut(visit),
            _ => {}
        }
    }
}

impl IrMailboxValue {
    pub(in crate::sim) fn validate(
        &self,
        model: &super::CheckedModel<'_>,
        formals: &[super::IrFormal],
        chandle_return: Option<bool>,
        string_return: Option<bool>,
    ) -> Result<(), super::IrValidationError> {
        match self {
            Self::Packed { value, .. } | Self::StringLiteral(value) if value.is_real() => {
                Err(super::IrValidationError::new(
                    "mailbox value",
                    "packed mailbox value cannot be real",
                ))
            }
            Self::Packed { .. } | Self::StringLiteral(_) => Ok(()),
            Self::Real { value, .. } if !value.is_real() => Err(super::IrValidationError::new(
                "mailbox value",
                "real mailbox value must be real",
            )),
            Self::Real { .. } => Ok(()),
            Self::String(value) => value.validate(model, string_return),
            Self::Handle(value) => value.validate(model, formals, chandle_return),
            Self::Native { value, type_id } => {
                if *type_id == 0 || *value >= model.native_values.len() {
                    return Err(super::IrValidationError::new(
                        "mailbox value",
                        "aggregate message needs a native value and a nonzero type",
                    ));
                }
                Ok(())
            }
            Self::Typed { type_id, value } => {
                if *type_id == 0 {
                    return Err(super::IrValidationError::new(
                        "mailbox value",
                        "nominal identity must be nonzero",
                    ));
                }
                value.validate(model, formals, chandle_return, string_return)
            }
        }
    }

    pub(in crate::sim) fn expressions(&self, visit: &mut impl FnMut(&IrExpr)) {
        match self {
            Self::Packed { value, .. } | Self::Real { value, .. } | Self::StringLiteral(value) => {
                visit(value)
            }
            Self::String(value) => value.expressions(visit),
            Self::Handle(value) => value.expressions(visit),
            Self::Typed { value, .. } => value.expressions(visit),
            Self::Native { .. } => {}
        }
    }

    pub(in crate::sim) fn expressions_mut(&mut self, visit: &mut impl FnMut(&mut IrExpr)) {
        match self {
            Self::Packed { value, .. } | Self::Real { value, .. } | Self::StringLiteral(value) => {
                visit(value)
            }
            Self::String(value) => value.expressions_mut(visit),
            Self::Handle(value) => value.expressions_mut(visit),
            Self::Typed { value, .. } => value.expressions_mut(visit),
            Self::Native { .. } => {}
        }
    }
}

impl IrMailboxTarget {
    /// The C lvalue address the retrieval writes through, or `None` for a
    /// lexical native value (SIM-017), which names no model signal.
    pub(in crate::sim) fn address(&self) -> Option<&str> {
        match self {
            Self::AtDelivery(target) | Self::Typed { target, .. } => target.address(),
            Self::Native { .. } => None,
            Self::Packed { addr, .. }
            | Self::Ref { addr }
            | Self::Real { addr, .. }
            | Self::String { addr }
            | Self::Handle { addr } => Some(addr),
        }
    }

    pub(in crate::sim) fn validate(&self) -> Result<(), super::IrValidationError> {
        if let Self::AtDelivery(target) = self {
            if matches!(**target, Self::AtDelivery(_) | Self::Native { .. }) {
                return Err(super::IrValidationError::new(
                    "mailbox target",
                    "delivery-time storage must name one direct destination",
                ));
            }
            return target.validate();
        }
        if let Self::Typed { type_id, target } = self {
            if *type_id == 0 {
                return Err(super::IrValidationError::new(
                    "mailbox target",
                    "nominal identity must be nonzero",
                ));
            }
            return target.validate();
        }
        if let Self::Native { type_id, .. } = self {
            if *type_id == 0 {
                return Err(super::IrValidationError::new(
                    "mailbox target",
                    "aggregate message type must be nonzero",
                ));
            }
            return Ok(());
        }
        let (addr, width) = match self {
            Self::Packed { addr, width, .. } => (addr, Some(*width)),
            Self::Ref { addr } => (addr, None),
            Self::AtDelivery(_) | Self::Typed { .. } | Self::Native { .. } => {
                unreachable!("handled above")
            }
            Self::Real { addr, .. } | Self::String { addr } | Self::Handle { addr } => (addr, None),
        };
        if addr.is_empty() || width == Some(0) {
            return Err(super::IrValidationError::new(
                "mailbox target",
                "writable target address and packed width must be non-empty",
            ));
        }
        Ok(())
    }
}

impl IrMailboxExpr {
    pub(in crate::sim) fn validate(
        &self,
        model: &super::CheckedModel<'_>,
        formals: &[super::IrFormal],
        chandle_return: Option<bool>,
    ) -> Result<(), super::IrValidationError> {
        match self {
            Self::Null => Ok(()),
            Self::Read(value) => value.validate(model, formals, chandle_return),
            Self::New { bound, element } => {
                if bound.is_real() {
                    return Err(super::IrValidationError::new(
                        "mailbox constructor",
                        "mailbox bound must be integral",
                    ));
                }
                if let IrMailboxElement::Packed { width, .. } = element {
                    if *width == 0 {
                        return Err(super::IrValidationError::new(
                            "mailbox constructor",
                            "mailbox packed element width must be non-zero",
                        ));
                    }
                }
                Ok(())
            }
        }
    }

    pub(in crate::sim) fn expressions(&self, visit: &mut impl FnMut(&IrExpr)) {
        match self {
            Self::Read(value) => value.expressions(visit),
            Self::New { bound, .. } => visit(bound),
            Self::Null => {}
        }
    }

    pub(in crate::sim) fn expressions_mut(&mut self, visit: &mut impl FnMut(&mut IrExpr)) {
        match self {
            Self::Read(value) => value.expressions_mut(visit),
            Self::New { bound, .. } => visit(bound),
            Self::Null => {}
        }
    }
}

impl IrObjectQuery {
    /// The destination of a `try_get`/`try_peek` query.
    pub(in crate::sim) fn mailbox_target(&self) -> Option<&IrMailboxTarget> {
        match self {
            Self::MailboxTryGet { target, .. } => Some(target),
            _ => None,
        }
    }

    pub(in crate::sim) fn validate(
        &self,
        model: &super::CheckedModel<'_>,
        formals: &[super::IrFormal],
        chandle_return: Option<bool>,
        string_return: Option<bool>,
    ) -> Result<(), super::IrValidationError> {
        match self {
            Self::HandleCapture(handle) | Self::EventTriggerCount(handle) => {
                handle.validate(model, formals, chandle_return)
            }
            Self::EventCapture(_) => Ok(()),
            Self::StringAtoi(_, base) if !matches!(base, 2 | 8 | 10 | 16) => Err(
                super::IrValidationError::new("string", "invalid numeric base"),
            ),
            Self::StringLen(value)
            | Self::StringCapture(value)
            | Self::StringGetc(value, _)
            | Self::StringAtoi(value, _)
            | Self::StringAtoreal(value)
            | Self::StringPacked(value)
            | Self::StringDigest(value) => value.validate(model, string_return),
            Self::StringCompare(a, b, _) => {
                a.validate(model, string_return)?;
                b.validate(model, string_return)
            }
            Self::StringInside { value, items } => {
                if items.is_empty() {
                    return Err(super::IrValidationError::new(
                        "string",
                        "string inside set is empty",
                    ));
                }
                value.validate(model, string_return)?;
                for item in items {
                    match item {
                        IrStringInsideItem::Value(value) => value.validate(model, string_return)?,
                        IrStringInsideItem::Array(array) => array.validate(
                            model,
                            formals,
                            chandle_return,
                            super::IrContainerElement::is_string,
                        )?,
                        IrStringInsideItem::Range { low, high } => {
                            low.validate(model, string_return)?;
                            high.validate(model, string_return)?;
                        }
                    }
                }
                Ok(())
            }
            Self::ChandleEq(a, b) => {
                a.validate(model, formals, chandle_return)?;
                b.validate(model, formals, chandle_return)
            }
            Self::HandleInside { handle, array } => {
                handle.validate(model, formals, chandle_return)?;
                array.validate(
                    model,
                    formals,
                    chandle_return,
                    super::IrContainerElement::is_handle,
                )
            }
            Self::ClassKey(handle) => handle.validate(model, formals, chandle_return),
            Self::SemaphoreTryGet(receiver, keys) => {
                receiver.validate(model, formals, chandle_return)?;
                if keys.is_real() {
                    Err(super::IrValidationError::new(
                        "semaphore",
                        "semaphore key count must be integral",
                    ))
                } else {
                    Ok(())
                }
            }
            Self::MailboxNum(mailbox) => mailbox.validate(model, formals, chandle_return),
            Self::MailboxTryPut { mailbox, value } => {
                mailbox.validate(model, formals, chandle_return)?;
                value.validate(model, formals, chandle_return, string_return)
            }
            Self::MailboxTryGet {
                mailbox, target, ..
            } => {
                mailbox.validate(model, formals, chandle_return)?;
                target.validate()
            }
            Self::MailboxEq(a, b) => {
                a.validate(model, formals, chandle_return)?;
                b.validate(model, formals, chandle_return)
            }
            Self::ProcessEq(a, b) => {
                a.validate(model, formals)?;
                b.validate(model, formals)
            }
            Self::ProcessStatus(value) => value.validate(model, formals),
            Self::ArrayQuery(query) => query.validate(model, string_return),
            Self::VirtualInterfaceInstance {
                handle, interface, ..
            } => {
                if *interface >= model.virtual_interfaces.len() {
                    return Err(super::IrValidationError::new(
                        "virtual interface",
                        "instance query names an unknown virtual interface descriptor",
                    ));
                }
                handle.validate(model, formals, chandle_return)
            }
            Self::Coverage(query) => {
                if let Some(coverage_type) = query.coverage_type() {
                    if coverage_type >= model.coverage_types.len() {
                        return Err(super::IrValidationError::new(
                            "coverage",
                            "type coverage query names an unknown covergroup type",
                        ));
                    }
                }
                match query.chandle() {
                    Some(record) => record.validate(model, formals, chandle_return),
                    None => Ok(()),
                }
            }
        }
    }
    pub(in crate::sim) fn expressions(&self, visit: &mut impl FnMut(&IrExpr)) {
        match self {
            Self::HandleCapture(handle) | Self::EventTriggerCount(handle) => {
                handle.expressions(visit)
            }
            Self::EventCapture(IrEventRef::Array { indices, .. }) => {
                for index in indices {
                    visit(index);
                }
            }
            Self::EventCapture(_) => {}
            Self::StringLen(value)
            | Self::StringCapture(value)
            | Self::StringAtoi(value, _)
            | Self::StringAtoreal(value)
            | Self::StringPacked(value)
            | Self::StringDigest(value) => value.expressions(visit),
            Self::StringGetc(value, index) => {
                value.expressions(visit);
                visit(index);
            }
            Self::StringCompare(a, b, _) => {
                a.expressions(visit);
                b.expressions(visit);
            }
            Self::StringInside { value, items } => {
                value.expressions(visit);
                for item in items {
                    match item {
                        IrStringInsideItem::Value(value) => value.expressions(visit),
                        IrStringInsideItem::Array(array) => array.expressions(visit),
                        IrStringInsideItem::Range { low, high } => {
                            low.expressions(visit);
                            high.expressions(visit);
                        }
                    }
                }
            }
            Self::ChandleEq(a, b) => {
                a.expressions(visit);
                b.expressions(visit);
            }
            Self::HandleInside { handle, array } => {
                handle.expressions(visit);
                array.expressions(visit);
            }
            Self::ClassKey(handle) => handle.expressions(visit),
            Self::SemaphoreTryGet(receiver, keys) => {
                receiver.expressions(visit);
                visit(keys);
            }
            Self::MailboxNum(mailbox) => mailbox.expressions(visit),
            Self::MailboxTryPut { mailbox, value } => {
                mailbox.expressions(visit);
                value.expressions(visit);
            }
            Self::MailboxTryGet { mailbox, .. } => mailbox.expressions(visit),
            Self::MailboxEq(a, b) => {
                a.expressions(visit);
                b.expressions(visit);
            }
            Self::ProcessEq(a, b) => {
                a.expressions(visit);
                b.expressions(visit);
            }
            Self::ProcessStatus(value) => value.expressions(visit),
            Self::ArrayQuery(query) => query.expressions(visit),
            Self::VirtualInterfaceInstance { handle, .. } => handle.expressions(visit),
            Self::Coverage(query) => {
                if let Some(record) = query.chandle() {
                    record.expressions(visit);
                }
            }
        }
    }
    pub(in crate::sim) fn expressions_mut(&mut self, visit: &mut impl FnMut(&mut IrExpr)) {
        match self {
            Self::HandleCapture(handle) | Self::EventTriggerCount(handle) => {
                handle.expressions_mut(visit)
            }
            Self::EventCapture(IrEventRef::Array { indices, .. }) => {
                for index in indices {
                    visit(index);
                }
            }
            Self::EventCapture(_) => {}
            Self::StringLen(value)
            | Self::StringCapture(value)
            | Self::StringAtoi(value, _)
            | Self::StringAtoreal(value)
            | Self::StringPacked(value)
            | Self::StringDigest(value) => value.expressions_mut(visit),
            Self::StringGetc(value, index) => {
                value.expressions_mut(visit);
                visit(index);
            }
            Self::StringCompare(a, b, _) => {
                a.expressions_mut(visit);
                b.expressions_mut(visit);
            }
            Self::StringInside { value, items } => {
                value.expressions_mut(visit);
                for item in items {
                    match item {
                        IrStringInsideItem::Value(value) => value.expressions_mut(visit),
                        IrStringInsideItem::Array(array) => array.expressions_mut(visit),
                        IrStringInsideItem::Range { low, high } => {
                            low.expressions_mut(visit);
                            high.expressions_mut(visit);
                        }
                    }
                }
            }
            Self::ChandleEq(a, b) => {
                a.expressions_mut(visit);
                b.expressions_mut(visit);
            }
            Self::HandleInside { handle, array } => {
                handle.expressions_mut(visit);
                array.expressions_mut(visit);
            }
            Self::ClassKey(handle) => handle.expressions_mut(visit),
            Self::SemaphoreTryGet(receiver, keys) => {
                receiver.expressions_mut(visit);
                visit(keys);
            }
            Self::MailboxNum(mailbox) => mailbox.expressions_mut(visit),
            Self::MailboxTryPut { mailbox, value } => {
                mailbox.expressions_mut(visit);
                value.expressions_mut(visit);
            }
            Self::MailboxTryGet { mailbox, .. } => mailbox.expressions_mut(visit),
            Self::MailboxEq(a, b) => {
                a.expressions_mut(visit);
                b.expressions_mut(visit);
            }
            Self::ProcessEq(a, b) => {
                a.expressions_mut(visit);
                b.expressions_mut(visit);
            }
            Self::ProcessStatus(value) => value.expressions_mut(visit),
            Self::ArrayQuery(query) => query.expressions_mut(visit),
            Self::VirtualInterfaceInstance { handle, .. } => handle.expressions_mut(visit),
            Self::Coverage(query) => {
                if let Some(record) = query.chandle_mut() {
                    record.expressions_mut(visit);
                }
            }
        }
    }
}

impl IrObjectStmt {
    /// The destination of a mailbox `get`/`peek`/`try_get`/`try_peek`.
    pub(in crate::sim) fn mailbox_target(&self) -> Option<&IrMailboxTarget> {
        match self {
            Self::MailboxGet(_, _, target, _)
            | Self::MailboxGetLocal(_, _, target, _)
            | Self::MailboxTryGet(_, _, target, _)
            | Self::MailboxTryGetLocal(_, _, target, _) => Some(target),
            _ => None,
        }
    }

    pub(in crate::sim) fn validate(
        &self,
        model: &super::CheckedModel<'_>,
        formals: &[super::IrFormal],
        chandle_return: Option<bool>,
        string_return: Option<bool>,
    ) -> Result<(), super::IrValidationError> {
        match self {
            Self::StaticEffectCheck {
                what,
                location,
                subroutine,
            } if what.is_empty() || location.is_empty() || subroutine.is_empty() => Err(
                super::IrValidationError::new("static effect", "check must name its statement"),
            ),
            Self::StaticEffectCheck { .. } => Ok(()),
            Self::StringPrint(value) => value.validate(model, string_return),
            Self::StringItoa(_, _, base) if !matches!(base, 2 | 8 | 10 | 16) => Err(
                super::IrValidationError::new("string", "invalid numeric base"),
            ),
            Self::StringAssign(index, value) => {
                object_type(model, *index, IrObjectType::String)?;
                value.validate(model, string_return)
            }
            Self::StringAssignLocal(name, value) => {
                if name.is_empty() {
                    return Err(super::IrValidationError::new(
                        "string local",
                        "local name must not be empty",
                    ));
                }
                value.validate(model, string_return)
            }
            Self::StringPutcLocal(name, index, value) => {
                if name.is_empty() {
                    return Err(super::IrValidationError::new(
                        "string local",
                        "local name must not be empty",
                    ));
                }
                let _ = (index, model, formals);
                let _ = value;
                Ok(())
            }
            Self::StringItoaLocal(name, value, base) => {
                if name.is_empty() || !matches!(base, 2 | 8 | 10 | 16) {
                    return Err(super::IrValidationError::new(
                        "string local",
                        "invalid local string conversion",
                    ));
                }
                let _ = value;
                Ok(())
            }
            Self::StringRealtoaLocal(name, value) => {
                if name.is_empty() || !value.is_real() {
                    return Err(super::IrValidationError::new(
                        "string local",
                        "realtoa requires a named string local and real argument",
                    ));
                }
                Ok(())
            }
            Self::StringPutc(index, _, _) | Self::StringItoa(index, _, _) => {
                object_type(model, *index, IrObjectType::String)
            }
            Self::StringRealtoa(index, value) => {
                object_type(model, *index, IrObjectType::String)?;
                if !value.is_real() {
                    return Err(super::IrValidationError::new(
                        "string",
                        "realtoa requires a real argument",
                    ));
                }
                Ok(())
            }
            Self::ChandleDeclareLocal(name, value) | Self::ChandleDeclareShared(name, value) => {
                if name.is_empty() {
                    return Err(super::IrValidationError::new(
                        "chandle local",
                        "local name must not be empty",
                    ));
                }
                value
                    .as_ref()
                    .map(|value| value.validate(model, formals, chandle_return))
                    .unwrap_or(Ok(()))
            }
            Self::ChandleAssign(index, value) => {
                pointer_object_type(model, *index)?;
                value.validate(model, formals, chandle_return)
            }
            Self::ChandleAssignLocal(name, value) => {
                if name.is_empty() {
                    return Err(super::IrValidationError::new(
                        "chandle local",
                        "local name must not be empty",
                    ));
                }
                value.validate(model, formals, chandle_return)
            }
            Self::SemaphorePut(receiver, keys) | Self::SemaphoreGet(receiver, keys) => {
                receiver.validate(model, formals, chandle_return)?;
                if keys.is_real() {
                    Err(super::IrValidationError::new(
                        "semaphore",
                        "semaphore key count must be integral",
                    ))
                } else {
                    Ok(())
                }
            }
            Self::MailboxAssign(index, value) => {
                object_type(model, *index, IrObjectType::Chandle)?;
                value.validate(model, formals, chandle_return)
            }
            Self::MailboxAssignLocal(name, value) => {
                if name.is_empty() {
                    return Err(super::IrValidationError::new(
                        "mailbox local",
                        "local name must not be empty",
                    ));
                }
                value.validate(model, formals, chandle_return)
            }
            Self::MailboxPut(index, mailbox, value, _try) => {
                object_type(model, *index, IrObjectType::Chandle)?;
                mailbox.validate(model, formals, chandle_return)?;
                value.validate(model, formals, chandle_return, string_return)
            }
            Self::MailboxTryPut(index, mailbox, value) => {
                object_type(model, *index, IrObjectType::Chandle)?;
                mailbox.validate(model, formals, chandle_return)?;
                value.validate(model, formals, chandle_return, string_return)
            }
            Self::MailboxGet(index, mailbox, target, _try) => {
                object_type(model, *index, IrObjectType::Chandle)?;
                mailbox.validate(model, formals, chandle_return)?;
                target.validate()
            }
            Self::MailboxTryGet(index, mailbox, target, _peek) => {
                object_type(model, *index, IrObjectType::Chandle)?;
                mailbox.validate(model, formals, chandle_return)?;
                target.validate()
            }
            Self::MailboxPutLocal(name, mailbox, value, _try) => {
                if name.is_empty() {
                    return Err(super::IrValidationError::new(
                        "mailbox local",
                        "local name must not be empty",
                    ));
                }
                mailbox.validate(model, formals, chandle_return)?;
                value.validate(model, formals, chandle_return, string_return)
            }
            Self::MailboxTryPutLocal(name, mailbox, value) => {
                if name.is_empty() {
                    return Err(super::IrValidationError::new(
                        "mailbox local",
                        "local name must not be empty",
                    ));
                }
                mailbox.validate(model, formals, chandle_return)?;
                value.validate(model, formals, chandle_return, string_return)
            }
            Self::MailboxGetLocal(name, mailbox, target, _try) => {
                if name.is_empty() {
                    return Err(super::IrValidationError::new(
                        "mailbox local",
                        "local name must not be empty",
                    ));
                }
                mailbox.validate(model, formals, chandle_return)?;
                target.validate()
            }
            Self::MailboxTryGetLocal(name, mailbox, target, _peek) => {
                if name.is_empty() {
                    return Err(super::IrValidationError::new(
                        "mailbox local",
                        "local name must not be empty",
                    ));
                }
                mailbox.validate(model, formals, chandle_return)?;
                target.validate()
            }
            Self::ProcessDeclareLocal(name, value) => {
                if name.is_empty() {
                    return Err(super::IrValidationError::new(
                        "process local",
                        "local name must not be empty",
                    ));
                }
                value
                    .as_ref()
                    .map(|value| value.validate(model, formals))
                    .unwrap_or(Ok(()))
            }
            Self::ProcessAssign(index, value) => {
                object_type(model, *index, IrObjectType::Process)?;
                value.validate(model, formals)
            }
            Self::ProcessAssignLocal(name, value) => {
                if name.is_empty() {
                    return Err(super::IrValidationError::new(
                        "process local",
                        "local name must not be empty",
                    ));
                }
                value.validate(model, formals)
            }
            Self::ProcessControl { target, .. } | Self::ProcessAwait(target) => {
                target.validate(model, formals)
            }
            Self::ProcessRandom { target, op } => {
                target.validate(model, formals)?;
                match op {
                    IrProcessRandom::Seed(seed) if seed.is_real() || seed.width != 32 => {
                        Err(super::IrValidationError::new(
                            "process srandom",
                            "seed must be a 32-bit integral value",
                        ))
                    }
                    IrProcessRandom::Seed(_) => Ok(()),
                    IrProcessRandom::SetState(state) => state.validate(model, string_return),
                }
            }
            Self::ObjectRandom { target, op } => {
                if !model.random.objects {
                    return Err(super::IrValidationError::new(
                        "object random",
                        "object random methods require object stream storage",
                    ));
                }
                target.validate(model, formals, chandle_return)?;
                match op {
                    IrProcessRandom::Seed(seed) if seed.is_real() || seed.width != 32 => {
                        Err(super::IrValidationError::new(
                            "object srandom",
                            "seed must be a 32-bit integral value",
                        ))
                    }
                    IrProcessRandom::Seed(_) => Ok(()),
                    IrProcessRandom::SetState(state) => state.validate(model, string_return),
                }
            }
        }
    }
    pub(in crate::sim) fn expressions(&self, visit: &mut impl FnMut(&IrExpr)) {
        match self {
            Self::StaticEffectCheck { .. } => {}
            Self::StringAssign(_, value)
            | Self::StringAssignLocal(_, value)
            | Self::StringPrint(value) => value.expressions(visit),
            Self::StringPutc(_, index, value) => {
                visit(index);
                visit(value);
            }
            Self::StringItoa(_, value, _) | Self::StringRealtoa(_, value) => visit(value),
            Self::StringPutcLocal(_, index, value) => {
                visit(index);
                visit(value);
            }
            Self::StringItoaLocal(_, value, _) | Self::StringRealtoaLocal(_, value) => visit(value),
            Self::ChandleDeclareLocal(_, Some(value))
            | Self::ChandleDeclareShared(_, Some(value)) => value.expressions(visit),
            Self::SemaphorePut(receiver, keys) | Self::SemaphoreGet(receiver, keys) => {
                receiver.expressions(visit);
                visit(keys);
            }
            Self::ChandleAssign(_, value) | Self::ChandleAssignLocal(_, value) => {
                value.expressions(visit)
            }
            Self::ProcessDeclareLocal(_, Some(value))
            | Self::ProcessAssign(_, value)
            | Self::ProcessAssignLocal(_, value)
            | Self::ProcessControl { target: value, .. }
            | Self::ProcessAwait(value) => value.expressions(visit),
            Self::ProcessRandom { target, op } => {
                target.expressions(visit);
                match op {
                    IrProcessRandom::Seed(seed) => visit(seed),
                    IrProcessRandom::SetState(state) => state.expressions(visit),
                }
            }
            Self::ObjectRandom { target, op } => {
                target.expressions(visit);
                match op {
                    IrProcessRandom::Seed(seed) => visit(seed),
                    IrProcessRandom::SetState(state) => state.expressions(visit),
                }
            }
            Self::ChandleDeclareLocal(_, None)
            | Self::ChandleDeclareShared(_, None)
            | Self::MailboxGet(..)
            | Self::MailboxGetLocal(..)
            | Self::ProcessDeclareLocal(_, None) => {}
            Self::MailboxAssign(_, value) | Self::MailboxAssignLocal(_, value) => {
                value.expressions(visit)
            }
            Self::MailboxPut(_, mailbox, value, _)
            | Self::MailboxPutLocal(_, mailbox, value, _) => {
                mailbox.expressions(visit);
                value.expressions(visit);
            }
            Self::MailboxTryPut(_, mailbox, value)
            | Self::MailboxTryPutLocal(_, mailbox, value) => {
                mailbox.expressions(visit);
                value.expressions(visit);
            }
            Self::MailboxTryGet(_, mailbox, _, _) | Self::MailboxTryGetLocal(_, mailbox, _, _) => {
                mailbox.expressions(visit)
            }
        }
    }
    pub(in crate::sim) fn expressions_mut(&mut self, visit: &mut impl FnMut(&mut IrExpr)) {
        match self {
            Self::StaticEffectCheck { .. } => {}
            Self::StringAssign(_, value)
            | Self::StringAssignLocal(_, value)
            | Self::StringPrint(value) => value.expressions_mut(visit),
            Self::StringPutc(_, index, value) => {
                visit(index);
                visit(value);
            }
            Self::StringItoa(_, value, _) | Self::StringRealtoa(_, value) => visit(value),
            Self::StringPutcLocal(_, index, value) => {
                visit(index);
                visit(value);
            }
            Self::StringItoaLocal(_, value, _) | Self::StringRealtoaLocal(_, value) => visit(value),
            Self::ChandleDeclareLocal(_, Some(value))
            | Self::ChandleDeclareShared(_, Some(value)) => value.expressions_mut(visit),
            Self::SemaphorePut(receiver, keys) | Self::SemaphoreGet(receiver, keys) => {
                receiver.expressions_mut(visit);
                visit(keys);
            }
            Self::ChandleAssign(_, value) | Self::ChandleAssignLocal(_, value) => {
                value.expressions_mut(visit)
            }
            Self::ProcessDeclareLocal(_, Some(value))
            | Self::ProcessAssign(_, value)
            | Self::ProcessAssignLocal(_, value)
            | Self::ProcessControl { target: value, .. }
            | Self::ProcessAwait(value) => value.expressions_mut(visit),
            Self::ProcessRandom { target, op } => {
                target.expressions_mut(visit);
                match op {
                    IrProcessRandom::Seed(seed) => visit(seed),
                    IrProcessRandom::SetState(state) => state.expressions_mut(visit),
                }
            }
            Self::ObjectRandom { target, op } => {
                target.expressions_mut(visit);
                match op {
                    IrProcessRandom::Seed(seed) => visit(seed),
                    IrProcessRandom::SetState(state) => state.expressions_mut(visit),
                }
            }
            Self::ChandleDeclareLocal(_, None)
            | Self::ChandleDeclareShared(_, None)
            | Self::MailboxGet(..)
            | Self::MailboxGetLocal(..)
            | Self::ProcessDeclareLocal(_, None) => {}
            Self::MailboxAssign(_, value) | Self::MailboxAssignLocal(_, value) => {
                value.expressions_mut(visit)
            }
            Self::MailboxPut(_, mailbox, value, _)
            | Self::MailboxPutLocal(_, mailbox, value, _) => {
                mailbox.expressions_mut(visit);
                value.expressions_mut(visit);
            }
            Self::MailboxTryPut(_, mailbox, value)
            | Self::MailboxTryPutLocal(_, mailbox, value) => {
                mailbox.expressions_mut(visit);
                value.expressions_mut(visit);
            }
            Self::MailboxTryGet(_, mailbox, _, _) | Self::MailboxTryGetLocal(_, mailbox, _, _) => {
                mailbox.expressions_mut(visit)
            }
        }
    }
}

impl IrChandleExpr {
    /// Validate a handle in a context that does not carry the enclosing
    /// function's formals: a formal index cannot be checked there.
    pub(in crate::sim) fn validate_shape(
        &self,
        model: &super::CheckedModel<'_>,
        chandle_return: Option<bool>,
    ) -> Result<(), super::IrValidationError> {
        match self {
            Self::FormalRead(_) => Ok(()),
            Self::Required { handle, .. } | Self::RequiredSynchronization { handle, .. } => {
                handle.validate_shape(model, chandle_return)
            }
            Self::VirtualInterfaceNested {
                handle,
                interface,
                slot,
                ..
            } => {
                Self::validate_nested_slot(model, *interface, *slot)?;
                handle.validate_shape(model, chandle_return)
            }
            _ => self.validate(model, &[], chandle_return),
        }
    }

    /// The container storage whose element a locator addresses, through
    /// any run-time item selects below it.
    pub(in crate::sim) fn located_container(&self) -> Option<usize> {
        match self {
            Self::ContainerElement { container, .. } => Some(*container),
            Self::ItemElement { base, .. } => base.located_container(),
            _ => None,
        }
    }

    /// The native value a run-time item locator starts from.
    pub(in crate::sim) fn located_native_root(&self) -> Option<usize> {
        match self {
            Self::NativeRoot(value) => Some(*value),
            Self::ItemElement { base, .. } => base.located_native_root(),
            _ => None,
        }
    }

    /// The type of the value a locator addresses.
    pub(in crate::sim) fn located_value<'a>(
        &self,
        model: &'a super::IrModel,
    ) -> Result<&'a super::IrContainerElement, super::IrValidationError> {
        let invalid =
            |message: &str| super::IrValidationError::new("value locator", message.to_owned());
        match self {
            Self::NativeRoot(value) => model
                .native_values
                .get(*value)
                .and_then(|value| model.native_types.get(value.ty))
                .ok_or_else(|| invalid("native value is out of bounds")),
            Self::ContainerElement {
                container,
                indices,
                key,
                ..
            } => {
                let container = model
                    .containers
                    .get(*container)
                    .ok_or_else(|| invalid("container index is out of bounds"))?;
                super::IrValueSlot::Element {
                    indices: indices.clone(),
                    key: key.as_deref().cloned(),
                }
                .located_shape(container)
            }
            Self::ItemElement {
                base,
                items,
                indices,
                dimensions,
            } => {
                let array =
                    super::native_values::native_leaf_type(base.located_value(model)?, items)
                        .ok_or_else(|| invalid("item path does not select an array"))?;
                match array {
                    super::IrContainerElement::FixedArray {
                        dimensions: declared,
                        element,
                    } if declared == dimensions && indices.len() == dimensions.len() => {
                        Ok(element.as_ref())
                    }
                    _ => Err(invalid("run-time index does not select a fixed array")),
                }
            }
            _ => Err(invalid("not a value locator")),
        }
    }

    /// Whether `slot` names a nested interface instance of descriptor
    /// `interface` whose entries select instances of its own descriptor.
    fn validate_nested_slot(
        model: &super::IrModel,
        interface: usize,
        slot: usize,
    ) -> Result<(), super::IrValidationError> {
        let invalid = || {
            super::IrValidationError::new(
                "virtual interface",
                "nested interface instance slot is out of bounds",
            )
        };
        let descriptor = model
            .virtual_interfaces
            .get(interface)
            .ok_or_else(invalid)?;
        let nested = descriptor.nested.get(slot).ok_or_else(invalid)?;
        let child = model
            .virtual_interfaces
            .get(nested.interface)
            .ok_or_else(invalid)?;
        if descriptor.instances.iter().any(|instance| {
            instance.nested.len() != descriptor.nested.len()
                || instance
                    .nested
                    .get(slot)
                    .copied()
                    .flatten()
                    .is_some_and(|index| index >= child.instances.len())
        }) {
            return Err(invalid());
        }
        Ok(())
    }

    /// A side-effect-free read of handle storage, possibly null-checked:
    /// a receiver that may be evaluated again at every use.
    pub(in crate::sim) fn is_plain_receiver(&self) -> bool {
        match self {
            Self::Read(_) | Self::LocalRead(_) | Self::FormalRead(_) => true,
            Self::Required { handle, .. } | Self::RequiredSynchronization { handle, .. } => {
                handle.is_plain_receiver()
            }
            _ => false,
        }
    }

    pub(in crate::sim) fn validate(
        &self,
        model: &super::CheckedModel<'_>,
        formals: &[super::IrFormal],
        chandle_return: Option<bool>,
    ) -> Result<(), super::IrValidationError> {
        match self {
            Self::SemaphoreNew(keys) => {
                if keys.is_real() {
                    return Err(super::IrValidationError::new(
                        "semaphore",
                        "key count must be integral",
                    ));
                }
                Ok(())
            }
            Self::Construct(index) => {
                if *index < model.class_allocations.len() {
                    Ok(())
                } else {
                    Err(super::IrValidationError::new(
                        "class allocation",
                        "recipe index is out of bounds",
                    ))
                }
            }
            Self::InterfaceInstance {
                interface,
                instance,
            } => {
                if model
                    .virtual_interfaces
                    .get(*interface)
                    .and_then(|v| v.instances.get(*instance))
                    .is_some()
                {
                    Ok(())
                } else {
                    Err(super::IrValidationError::new(
                        "virtual interface",
                        "instance index is out of bounds",
                    ))
                }
            }
            Self::VirtualInterfaceNested {
                handle,
                interface,
                slot,
                ..
            } => {
                Self::validate_nested_slot(model, *interface, *slot)?;
                handle.validate(model, formals, chandle_return)
            }
            Self::Conditional {
                predicate,
                then,
                otherwise,
            } => {
                if predicate.is_real() {
                    return Err(super::IrValidationError::new(
                        "chandle conditional",
                        "predicate must be integral",
                    ));
                }
                then.validate(model, formals, chandle_return)?;
                otherwise.validate(model, formals, chandle_return)
            }
            Self::Null => Ok(()),
            Self::RandInstance { problem, inst } => {
                if model
                    .rand_problems
                    .get(*problem)
                    .is_none_or(|problem| problem.units.is_empty())
                    || inst.is_real()
                {
                    return Err(super::IrValidationError::new(
                        "randomize instance",
                        "needs a problem with units and an integral instance",
                    ));
                }
                Ok(())
            }
            Self::Required { handle, .. } | Self::RequiredSynchronization { handle, .. } => {
                handle.validate(model, formals, chandle_return)
            }
            Self::ClassFromKey(key) => {
                if (key.width, key.signed) != (super::CLASS_KEY_WIDTH, false) {
                    return Err(super::IrValidationError::new(
                        "class key",
                        "a class key is an unsigned 64-bit value",
                    ));
                }
                Ok(())
            }
            Self::CopyClass { class, source } => {
                if *class >= model.classes.len() {
                    return Err(super::IrValidationError::new(
                        "class copy",
                        "class index is out of bounds",
                    ));
                }
                source.validate(model, formals, chandle_return)
            }
            Self::Mailbox(mailbox) => mailbox.validate(model, formals, chandle_return),
            Self::Process(process) | Self::PinnedProcess(process) => {
                process.validate(model, formals)
            }
            Self::ContainerElement {
                container,
                indices,
                key,
                ..
            } => {
                let Some(container) = model.container(*container) else {
                    return Err(super::IrValidationError::new(
                        "container element",
                        "container index is out of bounds",
                    ));
                };
                let slot = super::IrValueSlot::Element {
                    indices: indices.clone(),
                    key: key.as_deref().cloned(),
                };
                slot.located_element(container, chandle_return.map(|_| false), model)
                    .map(|_| ())
            }
            Self::NativeRoot(_) => self.located_value(model).map(|_| ()),
            Self::ItemElement { base, .. } => {
                self.located_value(model)?;
                base.validate(model, formals, chandle_return)
            }
            Self::NbaHold => Ok(()),
            Self::QueuePop { container, .. } => {
                if !model.container(*container).is_some_and(|container| {
                    container.element.is_handle()
                        && matches!(
                            container.kind,
                            super::containers::IrContainerKind::Queue { .. }
                        )
                }) {
                    return Err(super::IrValidationError::new(
                        "chandle",
                        "handle queue pop requires a handle queue",
                    ));
                }
                Ok(())
            }
            Self::EventObject(event) | Self::WaitedEvent(event) => match event.as_ref() {
                IrEventRef::Static(index) | IrEventRef::Array { array: index, .. }
                    if *index >= model.events.len() =>
                {
                    Err(super::IrValidationError::new(
                        "event object",
                        "event index is out of bounds",
                    ))
                }
                IrEventRef::Handle(handle) => handle.validate(model, formals, chandle_return),
                IrEventRef::Captured(name) if name.is_empty() => Err(
                    super::IrValidationError::new("event object", "captured name is empty"),
                ),
                _ => Ok(()),
            },
            Self::Verbatim(code) if !code.is_empty() => Ok(()),
            Self::Verbatim(_) => Err(super::IrValidationError::new(
                "chandle verbatim",
                "verbatim pointer expression must not be empty",
            )),
            Self::LocalRead(name) if name == "_ret" && chandle_return == Some(true) => Ok(()),
            Self::LocalRead(name) if !name.is_empty() => Ok(()),
            Self::LocalRead(_) => Err(super::IrValidationError::new(
                "chandle local",
                "local name must not be empty",
            )),
            Self::FormalRead(index) => {
                if formals.get(*index).is_some_and(|formal| formal.chandle) {
                    Ok(())
                } else {
                    Err(super::IrValidationError::new(
                        "chandle formal",
                        "index does not refer to a chandle formal",
                    ))
                }
            }
            Self::ContainerGet { container, index } => {
                let Some(container) = model.container(*container) else {
                    return Err(super::IrValidationError::new(
                        "chandle",
                        "container index is out of bounds",
                    ));
                };
                if !container.element.is_handle() || index.is_real() {
                    return Err(super::IrValidationError::new(
                        "chandle",
                        "chandle container read requires a handle element and integral index",
                    ));
                }
                if matches!(
                    container.kind,
                    super::containers::IrContainerKind::Associative {
                        key: super::containers::IrAssocKey::String
                    }
                ) {
                    return Err(super::IrValidationError::new(
                        "chandle",
                        "chandle container read by integral index requires an integral key",
                    ));
                }
                Ok(())
            }
            Self::ContainerGetNested { container, indices } => {
                let Some(container) = model.container(*container) else {
                    return Err(super::IrValidationError::new(
                        "chandle",
                        "container index is out of bounds",
                    ));
                };
                if indices.is_empty()
                    || indices.iter().any(IrExpr::is_real)
                    || !super::containers::nested_chandle_element(container, indices.len())
                {
                    return Err(super::IrValidationError::new(
                        "chandle",
                        "nested chandle container read has an invalid index path",
                    ));
                }
                if matches!(
                    container.kind,
                    super::containers::IrContainerKind::Associative {
                        key: super::containers::IrAssocKey::String
                    }
                ) {
                    return Err(super::IrValidationError::new(
                        "chandle",
                        "nested chandle container read by integral index requires an integral key",
                    ));
                }
                Ok(())
            }
            Self::EventEntry {
                container,
                index,
                key,
            } => {
                let valid = model.container(*container).is_some_and(|container| {
                    container.element.is_event()
                        && match &container.kind {
                            super::containers::IrContainerKind::Associative {
                                key: super::containers::IrAssocKey::String,
                            } => index.is_none() && key.is_some(),
                            super::containers::IrContainerKind::Associative { .. } => {
                                index.as_ref().is_some_and(|index| !index.is_real())
                                    && key.is_none()
                            }
                            _ => false,
                        }
                });
                if !valid {
                    return Err(super::IrValidationError::new(
                        "chandle",
                        "event entry requires an associative event array and its key",
                    ));
                }
                if let Some(key) = key {
                    key.validate(model, chandle_return.map(|_| false))?;
                }
                Ok(())
            }
            Self::AssociativeGet { container, key } => {
                let Some(container) = model.container(*container) else {
                    return Err(super::IrValidationError::new(
                        "chandle",
                        "container index is out of bounds",
                    ));
                };
                if !matches!(
                    container.kind,
                    super::containers::IrContainerKind::Associative {
                        key: super::containers::IrAssocKey::String
                    }
                ) || !container.element.is_handle()
                {
                    return Err(super::IrValidationError::new(
                        "chandle",
                        "associative chandle read requires a string-keyed handle array",
                    ));
                }
                key.validate(model, chandle_return.map(|_| false))
            }
            Self::Read(index) => pointer_object_type(model, *index),
            Self::Call {
                function,
                args,
                depth,
                receiver,
                ..
            } => {
                if depth.func_base && chandle_return.is_none() {
                    return Err(super::IrValidationError::new(
                        "chandle call",
                        "function-relative call depth outside a function",
                    ));
                }
                let callee = model.funcs.get(*function).ok_or_else(|| {
                    super::IrValidationError::new("chandle call", "function index is out of bounds")
                })?;
                if callee.receiver_class.is_some() != receiver.is_some() {
                    return Err(super::IrValidationError::new(
                        "object call",
                        "receiver does not match callee ABI",
                    ));
                }
                if let Some(receiver) = receiver {
                    receiver.validate(model, formals, chandle_return)?;
                }
                if !callee.ret_chandle || callee.formals.len() != args.len() {
                    return Err(super::IrValidationError::new(
                        "chandle call",
                        "callee must return chandle and have one typed argument per formal",
                    ));
                }
                let parameter_order = callee
                    .formals
                    .iter()
                    .filter(|formal| formal.is_address())
                    .chain(callee.formals.iter().filter(|formal| !formal.is_address()));
                for (arg, formal) in args.iter().zip(parameter_order) {
                    match (arg, formal) {
                        (IrCallArg::ChandleVal(value), formal)
                            if formal.chandle && !formal.is_address() =>
                        {
                            value.validate(model, formals, chandle_return)?;
                        }
                        (IrCallArg::Val(value), formal)
                            if !formal.chandle && !formal.is_address() =>
                        {
                            if value.is_real() != formal.real
                                || value.width != formal.width
                                || value.signed != formal.signed
                            {
                                return Err(super::IrValidationError::new(
                                    "chandle call",
                                    "packed argument type disagrees with its formal",
                                ));
                            }
                        }
                        (IrCallArg::StringVal(value), formal)
                            if formal.string && !formal.is_address() =>
                        {
                            value.validate(model, chandle_return.map(|handle| !handle))?;
                        }
                        (IrCallArg::EventVal(_), formal)
                            if formal.event && !formal.is_address() => {}
                        (IrCallArg::EventAddr(_) | IrCallArg::EventSlot(_), formal)
                            if formal.event && formal.is_address() => {}
                        (IrCallArg::ChandleAddr(addr), formal)
                            if formal.chandle && formal.is_out && !formal.is_ref() =>
                        {
                            if addr.is_empty() {
                                return Err(super::IrValidationError::new(
                                    "chandle call",
                                    "output address must not be empty",
                                ));
                            }
                        }
                        (IrCallArg::ElementRef(reference), formal)
                            if formal.is_ref()
                                && (formal.chandle
                                    == matches!(
                                        reference.kind,
                                        super::IrElementRefKind::Handle
                                    )) => {}
                        (IrCallArg::Container(_) | IrCallArg::ContainerValues { .. }, formal)
                            if formal.container.is_some() => {}
                        (IrCallArg::ChandleRefAddr(addr), formal)
                            if formal.chandle && formal.is_ref() =>
                        {
                            if addr.is_empty() {
                                return Err(super::IrValidationError::new(
                                    "chandle call",
                                    "reference address must not be empty",
                                ));
                            }
                        }
                        (
                            IrCallArg::OutAddr(_)
                            | IrCallArg::OutTemp { .. }
                            | IrCallArg::StringOutAddr(_)
                            | IrCallArg::StringOutTemp { .. },
                            formal,
                        ) if formal.is_out && !formal.is_ref() => {}
                        (IrCallArg::RefAddr { .. } | IrCallArg::StringRefAddr { .. }, formal)
                            if formal.is_ref() => {}
                        (
                            IrCallArg::FixedArray(_)
                            | IrCallArg::FixedValue(_)
                            | IrCallArg::RealArray(_)
                            | IrCallArg::RealArrayValues(_)
                            | IrCallArg::RealArrayCall { .. }
                            | IrCallArg::NativeValue(_)
                            | IrCallArg::NativeRefBound
                            | IrCallArg::NativeLeaves { .. }
                            | IrCallArg::NativeCall { .. },
                            _,
                        ) => {}
                        _ => {
                            return Err(super::IrValidationError::new(
                                "chandle call",
                                "argument kind does not match its chandle signature",
                            ));
                        }
                    }
                }
                Ok(())
            }
        }
    }

    pub(in crate::sim) fn expressions(&self, visit: &mut impl FnMut(&IrExpr)) {
        match self {
            Self::Conditional {
                predicate,
                then,
                otherwise,
            } => {
                visit(predicate);
                then.expressions(visit);
                otherwise.expressions(visit);
            }
            Self::AssociativeGet { key, .. } => key.expressions(visit),
            Self::EventEntry { index, key, .. } => {
                if let Some(index) = index {
                    visit(index);
                }
                if let Some(key) = key {
                    key.expressions(visit);
                }
            }
            Self::SemaphoreNew(index)
            | Self::ContainerGet { index, .. }
            | Self::RandInstance { inst: index, .. } => visit(index),
            Self::ContainerGetNested { indices, .. } => indices.iter().for_each(visit),
            Self::Call { args, receiver, .. } => {
                if let Some(receiver) = receiver {
                    receiver.expressions(visit);
                }
                for arg in args {
                    arg.expressions(visit);
                }
            }
            Self::EventObject(event) | Self::WaitedEvent(event) => event.expressions(visit),
            Self::ClassFromKey(key) => visit(key),
            Self::Required { handle, .. }
            | Self::RequiredSynchronization { handle, .. }
            | Self::CopyClass { source: handle, .. }
            | Self::VirtualInterfaceNested { handle, .. } => handle.expressions(visit),
            Self::Mailbox(mailbox) => mailbox.expressions(visit),
            Self::Process(process) | Self::PinnedProcess(process) => process.expressions(visit),
            Self::ContainerElement { indices, key, .. } => {
                indices.iter().for_each(&mut *visit);
                if let Some(key) = key {
                    key.expressions(visit);
                }
            }
            Self::NativeRoot(_) => {}
            Self::ItemElement { base, indices, .. } => {
                base.expressions(visit);
                indices.iter().for_each(&mut *visit);
            }
            Self::Null
            | Self::Construct(_)
            | Self::NbaHold
            | Self::InterfaceInstance { .. }
            | Self::Verbatim(_)
            | Self::Read(_)
            | Self::LocalRead(_)
            | Self::FormalRead(_)
            | Self::QueuePop { .. } => {}
        }
    }

    pub(in crate::sim) fn expressions_mut(&mut self, visit: &mut impl FnMut(&mut IrExpr)) {
        match self {
            Self::Conditional {
                predicate,
                then,
                otherwise,
            } => {
                visit(predicate);
                then.expressions_mut(visit);
                otherwise.expressions_mut(visit);
            }
            Self::AssociativeGet { key, .. } => key.expressions_mut(visit),
            Self::EventEntry { index, key, .. } => {
                if let Some(index) = index {
                    visit(index);
                }
                if let Some(key) = key {
                    key.expressions_mut(visit);
                }
            }
            Self::SemaphoreNew(index)
            | Self::ContainerGet { index, .. }
            | Self::RandInstance { inst: index, .. } => visit(index),
            Self::ContainerGetNested { indices, .. } => indices.iter_mut().for_each(visit),
            Self::Call { args, receiver, .. } => {
                if let Some(receiver) = receiver {
                    receiver.expressions_mut(visit);
                }
                for arg in args {
                    arg.expressions_mut(visit);
                }
            }
            Self::EventObject(event) | Self::WaitedEvent(event) => event.expressions_mut(visit),
            Self::ClassFromKey(key) => visit(key),
            Self::Required { handle, .. }
            | Self::RequiredSynchronization { handle, .. }
            | Self::CopyClass { source: handle, .. }
            | Self::VirtualInterfaceNested { handle, .. } => handle.expressions_mut(visit),
            Self::Mailbox(mailbox) => mailbox.expressions_mut(visit),
            Self::Process(process) | Self::PinnedProcess(process) => process.expressions_mut(visit),
            Self::ContainerElement { indices, key, .. } => {
                indices.iter_mut().for_each(&mut *visit);
                if let Some(key) = key {
                    key.expressions_mut(visit);
                }
            }
            Self::NativeRoot(_) => {}
            Self::ItemElement { base, indices, .. } => {
                base.expressions_mut(visit);
                indices.iter_mut().for_each(&mut *visit);
            }
            Self::Null
            | Self::Construct(_)
            | Self::NbaHold
            | Self::InterfaceInstance { .. }
            | Self::Verbatim(_)
            | Self::Read(_)
            | Self::LocalRead(_)
            | Self::FormalRead(_)
            | Self::QueuePop { .. } => {}
        }
    }
}

fn object_type(
    model: &super::IrModel,
    index: usize,
    ty: IrObjectType,
) -> Result<(), super::IrValidationError> {
    if model
        .objects
        .get(index)
        .is_some_and(|object| object.ty == ty)
    {
        Ok(())
    } else {
        Err(super::IrValidationError::new(
            "object",
            format!("index {index} does not refer to {ty:?} storage"),
        ))
    }
}

fn pointer_object_type(
    model: &super::IrModel,
    index: usize,
) -> Result<(), super::IrValidationError> {
    if model
        .objects
        .get(index)
        .is_some_and(|object| matches!(object.ty, IrObjectType::Chandle | IrObjectType::Semaphore))
    {
        Ok(())
    } else {
        Err(super::IrValidationError::new(
            "object",
            format!("index {index} does not refer to pointer storage"),
        ))
    }
}
