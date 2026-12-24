//! Safe, owned Rust facade over the Slang C ABI.
//!
//! [`compile`] receives the finished capture through the ABI v17 record
//! stream (see the `stream` module) and owns every decoded record. No Slang
//! pointer or native allocation escapes it.

#![deny(clippy::undocumented_unsafe_blocks)]
#![deny(unsafe_op_in_unsafe_fn)]
// Each archive must propagate through the Rust library boundary.
#![allow(clippy::duplicated_attributes)]

use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::Arc;
use std::{fmt, ptr, slice, str};

mod preprocessor;
mod sources;
use sources::{
    decode_edition_finding, decode_line_directive, decode_protected_envelope,
    decode_source_library, finish_line_directives, DecodedFsmPragma,
};
mod node_flags;
pub use node_flags::SemanticFlags;
mod semantics;
use semantics::{
    decode_semantic_edge, decode_semantic_node, decode_udp_row, decode_udp_table, PendingUdpRow,
    SemanticNodeContext, TextInterner, UdpOverlapValidator, UdpTableContext,
};
#[cfg(test)]
use semantics::{decode_semantic_operation, validate_semantic_subkind};
mod tokens;
use tokens::decode_lexical_token;
mod diagnostics;
use diagnostics::{decode_diagnostic, decode_related};
mod values;
use values::{
    decode_constant, decode_instance, decode_parameter, decode_type, decode_type_member,
    decode_type_range,
};
mod stream;
use stream::{sink_for, StreamBuilder};
mod metadata;
pub use metadata::{parse_metadata, DefinitionNames, MetadataRequest};
use metadata::{RawMetadataRequest, RawMetadataSink};

use crate::cancel::{CancelToken, Cancelled};

const ABI_VERSION: u32 = 89;
const INVALID_ID: u64 = u64::MAX;

const STATUS_OK: u32 = 0;
const STATUS_INVALID_ARGUMENT: u32 = 1;
const STATUS_LIMIT_EXCEEDED: u32 = 2;
const STATUS_FRONTEND_ERROR: u32 = 3;
const STATUS_INTERNAL_ERROR: u32 = 4;
const STATUS_SINK_ABORTED: u32 = 5;
const STATUS_CANCELLED: u32 = 6;

const COMPILE_LIBRARY_UNITS: u32 = 1 << 0;
const COMPILE_EDITION_VERILOG_2001: u32 = 1 << 1;
const COMPILE_EDITION_SYSTEMVERILOG_2009: u32 = 1 << 2;
const COMPILE_MERGED_COMPILATION_UNITS: u32 = 1 << 3;
const COMPILE_DELAY_SELECT_MIN: u32 = 1 << 4;
const COMPILE_DELAY_SELECT_MAX: u32 = 1 << 5;
const COMPILE_EDITOR: u32 = 1 << 6;
const SNAPSHOT_HAS_ERRORS: u32 = 1 << 0;
const SNAPSHOT_ANALYSIS_RAN: u32 = 1 << 1;
const SNAPSHOT_EDITION_VERILOG_2001: u32 = 1 << 8;
const SNAPSHOT_EDITION_SYSTEMVERILOG_2009: u32 = 1 << 9;
const SNAPSHOT_MERGED_COMPILATION_UNITS: u32 = 1 << 10;
const SNAPSHOT_DELAY_SELECT_MIN: u32 = 1 << 11;
const SNAPSHOT_DELAY_SELECT_MAX: u32 = 1 << 12;
const SNAPSHOT_EDITION_MASK: u32 =
    SNAPSHOT_EDITION_VERILOG_2001 | SNAPSHOT_EDITION_SYSTEMVERILOG_2009;
const SNAPSHOT_KNOWN_FLAGS: u32 = SNAPSHOT_HAS_ERRORS
    | SNAPSHOT_ANALYSIS_RAN
    | SNAPSHOT_EDITION_MASK
    | SNAPSHOT_MERGED_COMPILATION_UNITS
    | SNAPSHOT_DELAY_SELECT_MIN
    | SNAPSHOT_DELAY_SELECT_MAX;
const MAX_DEFINES: usize = 4_096;
const MAX_TOP_MODULES: usize = 4_096;
const MAX_INCLUDE_DIRS: usize = 4_096;
const MAX_PARAMETER_OVERRIDES: usize = 4_096;
const MAX_SYSTEM_SUBROUTINES: usize = 4_096;
const MAX_CONFIG_BYTES: u64 = 4 * 1024 * 1024;
// Keep in sync with the native bridge's kHardMax* ceilings, which clamp larger requests.
// They are structural, not resource budgets: only memory bounds a compile that reaches them.
/// Native ceiling on every capture record count (nodes, edges, UDP rows, constants, types,
/// instances, parameters, diagnostics, tokens, ranges and members). Snapshot references are
/// 32-bit compact IDs. A larger semantic-edge budget is rejected rather than clamped, because
/// the decoder validates UDP rows against the caller's edge limit.
pub const NATIVE_MAX_RECORDS: u64 = u32::MAX as u64;
/// Native ceiling on admitted source buffers. Slang's 28-bit buffer IDs are
/// shared with macro-expansion locations and wrap silently, so admitted
/// buffers stay well below that width.
pub const NATIVE_MAX_SOURCES: u64 = 1 << 24;
const MAX_SOURCES: usize = NATIVE_MAX_SOURCES as usize;

/// One admitted in-memory SystemVerilog compilation unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Source<'a> {
    pub name: &'a str,
    pub text: &'a str,
    /// The bytes Slang lexes in place of `text` when they are not UTF-8.
    /// Same length as `text`, whose offsets it shares.
    pub raw: Option<&'a [u8]>,
    /// Parse this source as a compilation unit. `false` preloads an admitted
    /// include buffer that can only be opened through Slang's in-memory cache.
    pub is_compilation_unit: bool,
    /// Parse this compilation unit using Slang's library-map grammar.
    pub is_library_map: bool,
    /// What `` `__FILE__`` reports for this buffer; `None` keeps the
    /// frontend's own name.
    pub macro_file_name: Option<&'a str>,
}

/// One source buffer assigned to an explicit named source library.
///
/// Library files are still admitted by the Rust side before entering the
/// cache-only native frontend. The library name is metadata for elaboration;
/// it does not authorize additional filesystem reads.
#[derive(Debug, Clone, Copy)]
pub struct LibrarySource<'a> {
    pub name: &'a str,
    pub text: &'a str,
    /// The bytes Slang lexes in place of `text`; see [`Source::raw`].
    pub raw: Option<&'a [u8]>,
    pub library: &'a str,
    /// Parse this library source using Slang's library-map grammar.
    pub is_library_map: bool,
    /// As [`Source::macro_file_name`].
    pub macro_file_name: Option<&'a str>,
}

/// Ordered library-scoped include lookup prefix. Contents must already be admitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryIncludeDir {
    pub library: String,
    pub path: String,
}

impl<'a> Source<'a> {
    pub fn compilation_unit(name: &'a str, text: &'a str) -> Self {
        Self {
            name,
            text,
            raw: None,
            is_compilation_unit: true,
            is_library_map: false,
            macro_file_name: None,
        }
    }

    pub fn include(name: &'a str, text: &'a str) -> Self {
        Self {
            name,
            text,
            raw: None,
            is_compilation_unit: false,
            is_library_map: false,
            macro_file_name: None,
        }
    }
}

/// One preprocessor definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Define {
    pub name: String,
    pub value: Option<String>,
}

/// One top-level parameter override, passed to Slang as `NAME=VALUE`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParameterOverride {
    pub name: String,
    pub value: String,
}

/// Explicit language policy applied to the complete compilation.
///
/// Preprocessor `` `begin_keywords `` regions can change lexical keyword
/// lookup, but they never change this compilation-wide semantic target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LanguageEdition {
    /// IEEE 1364-2001 Verilog semantics.
    Verilog2001,
    /// IEEE 1800-2009 SystemVerilog semantics.
    #[default]
    SystemVerilog2009,
}

impl LanguageEdition {
    /// The standard's publication year, as diagnostics name the edition
    /// (`IEEE 2001`).
    pub fn ieee_year(self) -> &'static str {
        match self {
            Self::Verilog2001 => "2001",
            Self::SystemVerilog2009 => "2009",
        }
    }

    fn compile_flag(self) -> u32 {
        match self {
            Self::Verilog2001 => COMPILE_EDITION_VERILOG_2001,
            Self::SystemVerilog2009 => COMPILE_EDITION_SYSTEMVERILOG_2009,
        }
    }

    fn from_snapshot_flags(flags: u32) -> Result<Self, SlangError> {
        match flags & SNAPSHOT_EDITION_MASK {
            SNAPSHOT_EDITION_VERILOG_2001 => Ok(Self::Verilog2001),
            SNAPSHOT_EDITION_SYSTEMVERILOG_2009 => Ok(Self::SystemVerilog2009),
            0 => Err(invalid_native(
                "snapshot does not identify its language edition",
            )),
            _ => Err(invalid_native(
                "snapshot identifies multiple language editions",
            )),
        }
    }
}

impl fmt::Display for LanguageEdition {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Verilog2001 => "v2001",
            Self::SystemVerilog2009 => "sv2009",
        })
    }
}

impl str::FromStr for LanguageEdition {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "v2001" => Ok(Self::Verilog2001),
            "sv2009" => Ok(Self::SystemVerilog2009),
            _ => Err(format!(
                "unsupported language edition `{value}` (expected v2001 or sv2009)"
            )),
        }
    }
}

/// Explicitly selects whether admitted compilation-unit buffers are parsed as
/// one unit or as one unit per buffer. Include-only buffers remain cache-only
/// inputs in either mode and retain the identity of their including source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CompilationUnitMode {
    /// Each admitted compilation-unit buffer has an independent preprocessor
    /// and `$unit` scope. This is the compatibility default.
    #[default]
    Separate,
    /// All admitted compilation-unit buffers are parsed in caller order as
    /// one syntax tree while retaining per-buffer source locations.
    Merged,
}

impl CompilationUnitMode {
    fn compile_flag(self) -> u32 {
        match self {
            Self::Separate => 0,
            Self::Merged => COMPILE_MERGED_COMPILATION_UNITS,
        }
    }

    fn from_snapshot_flags(flags: u32) -> Self {
        if flags & SNAPSHOT_MERGED_COMPILATION_UNITS != 0 {
            Self::Merged
        } else {
            Self::Separate
        }
    }
}

impl fmt::Display for CompilationUnitMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Separate => "separate",
            Self::Merged => "merged",
        })
    }
}

impl str::FromStr for CompilationUnitMode {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "separate" | "per-file" | "per_file" => Ok(Self::Separate),
            "merged" | "all" => Ok(Self::Merged),
            _ => Err(format!(
                "unsupported compilation-unit mode `{value}` (expected separate or merged)"
            )),
        }
    }
}

/// Which operand of every `min:typ:max` expression a compilation uses
/// (IEEE 1800-2009 11.12, 28.16.1: the choice is left to the tool). It is a
/// compile-time choice: the frontend's constant evaluation and the
/// simulator's lowering both read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DelaySelection {
    Min,
    /// The middle value; the default.
    #[default]
    Typical,
    Max,
}

impl DelaySelection {
    /// The selected operand index of a `min:typ:max` expression.
    pub fn operand(self) -> usize {
        match self {
            Self::Min => 0,
            Self::Typical => 1,
            Self::Max => 2,
        }
    }

    fn compile_flag(self) -> u32 {
        match self {
            Self::Min => COMPILE_DELAY_SELECT_MIN,
            Self::Typical => 0,
            Self::Max => COMPILE_DELAY_SELECT_MAX,
        }
    }

    fn from_snapshot_flags(flags: u32) -> Result<Self, SlangError> {
        match flags & (SNAPSHOT_DELAY_SELECT_MIN | SNAPSHOT_DELAY_SELECT_MAX) {
            0 => Ok(Self::Typical),
            SNAPSHOT_DELAY_SELECT_MIN => Ok(Self::Min),
            SNAPSHOT_DELAY_SELECT_MAX => Ok(Self::Max),
            _ => Err(invalid_native(
                "snapshot selects both minimum and maximum delays",
            )),
        }
    }
}

impl fmt::Display for DelaySelection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Min => "min",
            Self::Typical => "typ",
            Self::Max => "max",
        })
    }
}

impl str::FromStr for DelaySelection {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "min" => Ok(Self::Min),
            "typ" => Ok(Self::Typical),
            "max" => Ok(Self::Max),
            _ => Err(format!(
                "unsupported delay selection `{value}` (expected min, typ or max)"
            )),
        }
    }
}

/// Native and Rust-side capture limits for one compilation.
///
/// [`Limits::default`] suits library callers; the language server takes its
/// limits from `llg::config::AnalysisConfig::frontend_limits`.
/// [`Limits::simulator`] admits whole elaborated designs for batch simulation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub max_sources: u64,
    pub max_source_bytes: u64,
    pub max_diagnostics: u64,
    pub max_instances: u64,
    pub max_parameters: u64,
    pub max_types: u64,
    pub max_value_bits: u64,
    pub max_related_diagnostics: u64,
    pub max_output_bytes: u64,
    pub max_semantic_nodes: u64,
    /// Maximum semantic edges and UDP rows. Values above the native hard
    /// ceiling are rejected before the bridge is called.
    pub max_semantic_edges: u64,
    pub max_lexical_tokens: u64,
    pub max_type_ranges: u64,
    pub max_type_members: u64,
    pub max_constants: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_sources: 4_096,
            max_source_bytes: 128 * 1024 * 1024,
            max_diagnostics: 10_000,
            max_instances: 1_000_000,
            max_parameters: 1_000_000,
            max_types: 1_000_000,
            max_value_bits: 256 * 1024 * 1024,
            max_related_diagnostics: 80_000,
            max_output_bytes: 256 * 1024 * 1024,
            max_semantic_nodes: 4_000_000,
            max_semantic_edges: 16_000_000,
            max_lexical_tokens: 8_000_000,
            max_type_ranges: 4_000_000,
            max_type_members: 4_000_000,
            max_constants: 1_000_000,
        }
    }
}

impl Limits {
    /// Limits for capturing a whole elaborated design for simulation.
    ///
    /// No capture budget bounds the design: source, export and value-bit byte
    /// budgets are unlimited, and record counts and source buffers sit at their
    /// structural native ceilings ([`NATIVE_MAX_RECORDS`],
    /// [`NATIVE_MAX_SOURCES`]), so only available memory limits the frontend.
    /// A resource bound comes from the process-memory guard instead
    /// (`LLG_MEMORY_LIMIT_MB`).
    pub fn simulator() -> Self {
        Self {
            max_sources: NATIVE_MAX_SOURCES,
            max_source_bytes: u64::MAX,
            max_diagnostics: NATIVE_MAX_RECORDS,
            max_instances: NATIVE_MAX_RECORDS,
            max_parameters: NATIVE_MAX_RECORDS,
            max_types: NATIVE_MAX_RECORDS,
            max_value_bits: u64::MAX,
            max_related_diagnostics: NATIVE_MAX_RECORDS,
            max_output_bytes: u64::MAX,
            max_semantic_nodes: NATIVE_MAX_RECORDS,
            max_semantic_edges: NATIVE_MAX_RECORDS,
            max_lexical_tokens: NATIVE_MAX_RECORDS,
            max_type_ranges: NATIVE_MAX_RECORDS,
            max_type_members: NATIVE_MAX_RECORDS,
            max_constants: NATIVE_MAX_RECORDS,
        }
    }
}

/// Typed options for an in-memory Slang compilation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompileOptions {
    /// Complete compilation language policy. The default is SystemVerilog-2009.
    pub edition: LanguageEdition,
    /// Preprocessor definitions applied before parsing compilation units.
    pub defines: Vec<Define>,
    /// Explicit top module names; empty lets Slang select tops.
    pub top_modules: Vec<String>,
    /// Logical lookup prefixes for admitted include buffers. These paths do
    /// not authorize filesystem reads because the shim uses cache-only mode.
    pub include_dirs: Vec<String>,
    pub library_include_dirs: Vec<LibraryIncludeDir>,
    /// Top-level elaboration parameter overrides.
    pub parameter_overrides: Vec<ParameterOverride>,
    /// User-defined system-task/function prototypes accepted by Slang. Each
    /// entry uses the standard prototype spelling, for example
    /// `function int $probe(input logic value)`.
    pub system_subroutines: Vec<String>,
    /// Treat compilation units as library units so definitions are checked
    /// once without inferring and recursively elaborating design tops.
    pub library_units: bool,
    /// Omit the captured facts that only simulation reads, and bind the names
    /// that only tokens and navigation need (`LLG_SLANG_COMPILE_EDITOR`).
    pub editor: bool,
    /// Search order for named source libraries used by configuration rules.
    pub library_order: Vec<String>,
    /// Name of the default source library. `work` is used when omitted.
    pub default_library: Option<String>,
    /// Group admitted compilation-unit buffers before preprocessing. The
    /// default keeps each buffer as an independent compilation unit.
    pub compilation_unit_mode: CompilationUnitMode,
    /// The operand of every `min:typ:max` expression; typical by default.
    pub delay_selection: DelaySelection,
    /// The time scale of design elements that declare none (`--timescale`);
    /// `None` is the built-in [`SemanticTimeScale::DEFAULT`]. `Some` records
    /// that the user chose it, even when it equals the built-in one.
    pub default_time_scale: Option<SemanticTimeScale>,
    pub limits: Limits,
    /// Stops the compile, which then fails with [`SlangErrorKind::Cancelled`].
    pub cancel: CancelToken,
}

/// Sources and options borrowed for the duration of one blocking compile call.
#[derive(Debug, Clone, Copy)]
pub struct CompileRequest<'a> {
    pub sources: &'a [Source<'a>],
    pub library_sources: &'a [LibrarySource<'a>],
    pub options: &'a CompileOptions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SlangErrorKind {
    Cancelled,
    InvalidArgument,
    LimitExceeded,
    Frontend,
    Internal,
    InvalidNativeData,
}

/// Failure to invoke Slang or safely decode its output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlangError {
    kind: SlangErrorKind,
    message: String,
}

impl SlangError {
    fn new(kind: SlangErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn kind(&self) -> SlangErrorKind {
        self.kind
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for SlangError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for SlangError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticProvider {
    Compilation,
    Analysis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticSeverity {
    Ignored,
    Note,
    Warning,
    Error,
    Fatal,
}

/// Repository-owned projection of Slang v11's diagnostic subsystem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiagnosticSubsystem {
    Invalid,
    General,
    Lexer,
    Numeric,
    Preprocessor,
    Parser,
    Declarations,
    Expressions,
    Statements,
    Types,
    Lookup,
    SysFuncs,
    ConstEval,
    Compilation,
    Analysis,
    Meta,
    Driver,
    Tidy,
    Netlist,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SourceRange {
    pub file_id: u64,
    pub start: u64,
    pub end: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelatedDiagnostic {
    pub range: Option<SourceRange>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub provider: DiagnosticProvider,
    pub severity: DiagnosticSeverity,
    pub subsystem: DiagnosticSubsystem,
    pub code: u32,
    pub name: String,
    pub option_name: String,
    pub message: String,
    pub primary: Option<SourceRange>,
    pub related: Vec<RelatedDiagnostic>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub id: u64,
    pub name: String,
    pub byte_len: u64,
    /// Exact admitted in-memory contents; never populated by a disk read.
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceKind {
    Module,
    Interface,
    Program,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    pub id: u64,
    pub parent_id: Option<u64>,
    pub kind: InstanceKind,
    pub name: String,
    pub definition_name: String,
    pub declaration: Option<SourceRange>,
    pub parameter_start: u64,
    pub parameter_count: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeKind {
    Integral,
    Floating,
    String,
    Aggregate,
    Enum,
    PackedArray,
    FixedUnpackedArray,
    DynamicArray,
    AssociativeArray,
    Queue,
    PackedStruct,
    PackedUnion,
    UnpackedStruct,
    UnpackedUnion,
    Class,
    Chandle,
    Event,
    Void,
    VirtualInterface,
    /// An unsized unpacked dimension of a DPI import formal (SV 35.5.6.1).
    DpiOpenUnpacked,
    /// The sole unsized packed dimension of a DPI import formal.
    DpiOpenPacked,
    /// A covergroup type (IEEE 1800-2009 19.3).
    Covergroup,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeRangeKind {
    Packed,
    Unpacked,
    QueueBound,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeRange {
    pub left: i64,
    pub right: i64,
    pub kind: TypeRangeKind,
}

/// A field of a structure or union type; an enum type has one unnamed
/// member instead, its base type with the typedef the declared base names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeMember {
    pub name: String,
    pub type_id: u64,
    pub bit_offset: u64,
    pub bit_width: u64,
    /// Constant-table identity of an explicit aggregate member initializer.
    pub initializer_constant_id: Option<u64>,
    /// The typedef the member's declared type names (IEEE 1800-2009 37.23):
    /// the semantic node of the typedef declaration and the number of packed
    /// and unpacked (fixed-size, dynamic, queue or associative) dimensions
    /// declared above it.
    pub typedef: Option<(u64, u32)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Type {
    pub id: u64,
    pub kind: TypeKind,
    pub is_signed: bool,
    pub is_four_state: bool,
    pub is_fixed_size: bool,
    pub is_tagged: bool,
    pub bit_width: u64,
    pub display_name: String,
    /// Array/enum element or base type; for a `std::mailbox #(T)`
    /// specialization, the resolved `T`.
    pub element_type_id: Option<u64>,
    pub index_type_id: Option<u64>,
    pub range_start: u64,
    pub range_count: u64,
    pub member_start: u64,
    pub member_count: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConstantValue {
    None,
    Integer {
        is_signed: bool,
        bit_width: u64,
        value_words: Vec<u64>,
        unknown_words: Vec<u64>,
    },
    Real(f64),
    ShortReal(f32),
    /// Raw SystemVerilog string bytes; the language permits non-UTF-8 values.
    String(Vec<u8>),
    /// The elements of a fixed unpacked array from its left bound, or the
    /// members of an unpacked structure in declaration order.
    Elements(Vec<ConstantValue>),
    /// The member of an unpacked union that holds its value.
    Union {
        member: usize,
        value: Box<ConstantValue>,
    },
    Other(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Constant {
    pub value: ConstantValue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParameterKind {
    Value,
    Type,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameter {
    pub owner_instance_id: u64,
    pub kind: ParameterKind,
    pub is_local: bool,
    pub is_port: bool,
    pub name: String,
    pub declaration: Option<SourceRange>,
    pub type_id: Option<u64>,
    pub constant_id: Option<u64>,
}

/// Frontend-independent category of one elaborated semantic record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SemanticKind {
    Instance,
    Package,
    Class,
    GenerateScope,
    Port,
    Modport,
    InterfaceConnection,
    Net,
    Variable,
    Array,
    NamedEvent,
    Parameter,
    Process,
    ContinuousAssign,
    Primitive,
    Subroutine,
    Argument,
    Statement,
    Expression,
    SystemCall,
    MethodCall,
    FunctionCall,
    EnumConstant,
    Definition,
    Scope,
    TimingControl,
    NetAlias,
    AssertionExpr,
    /// A named class constraint block (IEEE 1800-2009 18.5).
    ConstraintBlock,
    /// One constraint item; the subkind is a `SEMANTIC_CONSTRAINT_*` code.
    Constraint,
    /// A functional-coverage declaration; the subkind is a
    /// `SEMANTIC_COVERAGE_*` code (IEEE 1800-2009 19).
    Coverage,
    /// A randsequence production or one of its rule and production-list
    /// nodes; the subkind is a `SEMANTIC_PRODUCTION_*` code (IEEE 1800-2009
    /// 18.17).
    Production,
    /// A specify block or one of its items; the subkind is a
    /// `SEMANTIC_SPECIFY_*` code (IEEE 1364-2001 14, IEEE 1800-2009 30).
    Specify,
    Unsupported,
}

const ARGUMENT_CONST_REF: u64 = 1 << 0;
const ARGUMENT_REF_STATIC: u64 = 1 << 1;
/// A `with function sample` formal of a covergroup (IEEE 1800-2009 19.8.1).
pub(crate) const ARGUMENT_COVERAGE_SAMPLE: u64 = 1 << 2;
/// Functional-coverage subkinds (IEEE 1800-2009 19).
pub(crate) const SEMANTIC_COVERAGE_GROUP: u32 = 1;
pub(crate) const SEMANTIC_COVERAGE_POINT: u32 = 2;
pub(crate) const SEMANTIC_COVERAGE_BIN: u32 = 3;
pub(crate) const SEMANTIC_COVERAGE_CROSS: u32 = 4;
pub(crate) const SEMANTIC_COVERAGE_BODY: u32 = 5;
/// Synthetic transition set and range list of a transition bin (19.5.1).
pub(crate) const SEMANTIC_COVERAGE_TRANS_SET: u32 = 6;
pub(crate) const SEMANTIC_COVERAGE_TRANS_RANGE: u32 = 7;
/// One operator of a cross bin select expression (19.6).
pub(crate) const SEMANTIC_COVERAGE_SELECT: u32 = 8;
/// Randsequence subkinds (IEEE 1800-2009 18.17); see the C header for the
/// edges each one carries.
pub(crate) const SEMANTIC_PRODUCTION_DECLARATION: u32 = 1;
pub(crate) const SEMANTIC_PRODUCTION_RULE: u32 = 2;
pub(crate) const SEMANTIC_PRODUCTION_ITEM: u32 = 3;
pub(crate) const SEMANTIC_PRODUCTION_CODE_BLOCK: u32 = 4;
pub(crate) const SEMANTIC_PRODUCTION_IF: u32 = 5;
pub(crate) const SEMANTIC_PRODUCTION_REPEAT: u32 = 6;
pub(crate) const SEMANTIC_PRODUCTION_CASE: u32 = 7;
/// Specify subkinds (ABI v28); see the C header for the edges each carries.
pub(crate) const SEMANTIC_SPECIFY_BLOCK: u32 = 1;
pub(crate) const SEMANTIC_SPECIFY_PATH: u32 = 2;
pub(crate) const SEMANTIC_SPECIFY_PULSE_STYLE: u32 = 3;
pub(crate) const SEMANTIC_SPECIFY_TIMING_CHECK: u32 = 4;
/// Module path auxiliary: `*>` (full) rather than `=>` (parallel).
pub(crate) const SPECIFY_PATH_FULL: u64 = 1 << 0;
/// Shifts of the two-bit polarity (0 unknown, 1 `+`, 2 `-`) and edge
/// (0 none, 1 posedge, 2 negedge, 3 edge) fields of a path's auxiliary.
pub(crate) const SPECIFY_PATH_POLARITY_SHIFT: u32 = 1;
pub(crate) const SPECIFY_PATH_EDGE_SHIFT: u32 = 3;
pub(crate) const SPECIFY_PATH_EDGE_POLARITY_SHIFT: u32 = 5;
pub(crate) const SPECIFY_PATH_FIELD_MASK: u64 = 3;
pub(crate) const SPECIFY_PATH_STATE_DEPENDENT: u64 = 1 << 7;
/// Pulse-style declaration codes (14.6.4 / 30.7.4).
pub(crate) const SPECIFY_PULSE_ONEVENT: u64 = 1;
pub(crate) const SPECIFY_PULSE_NOSHOWCANCELLED: u64 = 4;
/// System timing check codes, `$setup` (1) through `$nochange` (12).
pub(crate) const SPECIFY_CHECK_NOCHANGE: u64 = 12;
/// Timing check auxiliary fields (ABI v38): the kind in bits 0-7, the
/// six-bit transition mask of event argument `k` at
/// `SPECIFY_CHECK_EVENT_BITS * (k + 1)`, the empty argument positions from
/// bit 32 and the actual argument count from bit 48.
pub(crate) const SPECIFY_CHECK_KIND_MASK: u64 = 0xff;
pub(crate) const SPECIFY_CHECK_EVENT_BITS: u32 = 8;
pub(crate) const SPECIFY_CHECK_EMPTY_SHIFT: u32 = 32;
pub(crate) const SPECIFY_CHECK_COUNT_SHIFT: u32 = 48;
/// The six transition bits of an event mask: 01, 0x, 10, 1x, x0, x1.
pub(crate) const SPECIFY_EDGE_MASK: u64 = 0x3f;
/// A rule whose production list is a `rand join` (18.17.5).
pub(crate) const PRODUCTION_RULE_RAND_JOIN: u64 = 1 << 0;
/// A cross item names another cross (not 1800-2009 syntax).
pub(crate) const COVER_CROSS_OF_CROSS: u64 = 1 << 0;
/// Transition range-list repetition (`auxiliary` of a TRANS_RANGE node).
pub(crate) const COVER_REPEAT_NONE: u64 = 0;
pub(crate) const COVER_REPEAT_CONSECUTIVE: u64 = 1;
pub(crate) const COVER_REPEAT_NONCONSECUTIVE: u64 = 2;
pub(crate) const COVER_REPEAT_GOTO: u64 = 3;
/// Select-expression operator (`auxiliary` of a SELECT node).
pub(crate) const COVER_SELECT_CONDITION: u64 = 1;
pub(crate) const COVER_SELECT_NOT: u64 = 2;
pub(crate) const COVER_SELECT_AND: u64 = 3;
pub(crate) const COVER_SELECT_OR: u64 = 4;
pub(crate) const COVER_SELECT_OTHER: u64 = 5;
/// Covergroup qualifiers.
pub(crate) const COVERGROUP_EMBEDDED: u64 = 1 << 0;
pub(crate) const COVERGROUP_WITH_SAMPLE: u64 = 1 << 1;
pub(crate) const COVERGROUP_BLOCK_EVENT: u64 = 1 << 2;
pub(crate) const COVERGROUP_EXTENDS: u64 = 1 << 3;
/// Coverage bin kind (low two bits) and shape bits.
pub(crate) const COVERAGE_BIN_KIND_MASK: u64 = 3;
pub(crate) const COVERAGE_BIN_ARRAY: u64 = 1 << 2;
pub(crate) const COVERAGE_BIN_WILDCARD: u64 = 1 << 3;
pub(crate) const COVERAGE_BIN_DEFAULT: u64 = 1 << 4;
pub(crate) const COVERAGE_BIN_DEFAULT_SEQUENCE: u64 = 1 << 5;
pub(crate) const COVERAGE_BIN_TRANSITION: u64 = 1 << 6;
pub(crate) const COVERAGE_BIN_WITH: u64 = 1 << 7;
pub(crate) const COVERAGE_BIN_SET: u64 = 1 << 8;
pub(crate) const COVERAGE_BIN_SELECT: u64 = 1 << 9;
/// `@@(...)` block event list timing control (IEEE 1800-2009 19.3).
pub(crate) const SEMANTIC_TIMING_BLOCK_EVENT_LIST: u32 = 119;
/// Low byte of a variable's `auxiliary`: its resolved lifetime code.
pub(crate) const VARIABLE_LIFETIME_MASK: u64 = 0xff;
/// A variable or class property declared `const` (SV 6.20.6).
pub(crate) const VARIABLE_CONST: u64 = 1 << 8;
/// A class property declared `rand` or `randc` (IEEE 1800-2009 18.4).
pub(crate) const VARIABLE_RAND: u64 = 1 << 9;
pub(crate) const VARIABLE_RANDC: u64 = 1 << 10;
/// A class property declared `local` or `protected` (IEEE 1800-2009 8.18).
pub(crate) const VARIABLE_LOCAL: u64 = 1 << 11;
pub(crate) const VARIABLE_PROTECTED: u64 = 1 << 12;
/// Constraint item subkinds (IEEE 1800-2009 18.5).
pub(crate) const SEMANTIC_CONSTRAINT_LIST: u32 = 1;
pub(crate) const SEMANTIC_CONSTRAINT_EXPRESSION: u32 = 2;
pub(crate) const SEMANTIC_CONSTRAINT_IMPLICATION: u32 = 3;
pub(crate) const SEMANTIC_CONSTRAINT_CONDITIONAL: u32 = 4;
pub(crate) const SEMANTIC_CONSTRAINT_UNIQUENESS: u32 = 5;
pub(crate) const SEMANTIC_CONSTRAINT_DISABLE_SOFT: u32 = 6;
pub(crate) const SEMANTIC_CONSTRAINT_SOLVE_BEFORE: u32 = 7;
pub(crate) const SEMANTIC_CONSTRAINT_FOREACH: u32 = 8;
/// A `soft` expression constraint (a later-edition form).
pub(crate) const CONSTRAINT_SOFT: u64 = 1 << 0;
/// Constraint block qualifiers.
pub(crate) const CONSTRAINT_BLOCK_STATIC: u64 = 1 << 0;
pub(crate) const CONSTRAINT_BLOCK_PURE: u64 = 1 << 1;
pub(crate) const CONSTRAINT_BLOCK_EXTERN: u64 = 1 << 2;
pub(crate) const CONSTRAINT_BLOCK_EXPLICIT_EXTERN: u64 = 1 << 3;
pub(crate) const CONSTRAINT_BLOCK_INITIAL: u64 = 1 << 4;
pub(crate) const CONSTRAINT_BLOCK_EXTENDS: u64 = 1 << 5;
pub(crate) const CONSTRAINT_BLOCK_FINAL: u64 = 1 << 6;
pub(crate) const NET_VECTORED: u64 = 1 << 0;
pub(crate) const NET_SCALARED: u64 = 1 << 1;
pub(crate) const PORT_EXPLICIT_NAME: u64 = 1 << 0;
pub(crate) const PORT_CONNECTED_BY_NAME: u64 = 1 << 1;
/// Bits holding the header offset + 1 of a non-ANSI port (0: none).
pub(crate) const PORT_HEADER_OFFSET_SHIFT: u32 = 32;
pub(crate) const SUBROUTINE_STATIC: u64 = 1 << 0;
/// DPI-C import metadata copied from Slang's method flags and syntax.
pub(crate) const SUBROUTINE_DPI_IMPORT: u64 = 1 << 8;
pub(crate) const SUBROUTINE_DPI_CONTEXT: u64 = 1 << 9;
pub(crate) const SUBROUTINE_DPI_PURE: u64 = 1 << 10;
/// The subroutine is named by a DPI-C export declaration (every instance of
/// the declaring scope); `definition_name` carries its C identifier.
pub(crate) const SUBROUTINE_DPI_EXPORT: u64 = 1 << 11;
pub(crate) const SUBROUTINE_VIRTUAL: u64 = 1 << 1;
pub(crate) const SUBROUTINE_PURE: u64 = 1 << 2;
pub(crate) const SUBROUTINE_FINAL: u64 = 1 << 3;
pub(crate) const SUBROUTINE_CONSTRUCTOR: u64 = 1 << 4;
/// A class method declared `local` or `protected` (IEEE 1800-2009 8.18).
pub(crate) const SUBROUTINE_LOCAL: u64 = 1 << 5;
pub(crate) const SUBROUTINE_PROTECTED: u64 = 1 << 6;
/// A virtual class method prototype (`extern virtual`, `pure virtual`); kept
/// apart from [`SUBROUTINE_VIRTUAL`], which marks dispatched bodies.
pub(crate) const SUBROUTINE_PROTOTYPE_VIRTUAL: u64 = 1 << 7;
pub(crate) const CLASS_ABSTRACT: u64 = 1 << 0;
pub(crate) const CLASS_FINAL: u64 = 1 << 1;
pub(crate) const CLASS_INTERFACE: u64 = 1 << 2;
/// Definition-level `` `unconnected_drive`` state copied from Slang's
/// resolved module metadata.
pub(crate) const UNCONNECTED_PULL0: u64 = 1 << 16;
pub(crate) const UNCONNECTED_PULL1: u64 = 1 << 17;
/// Definition facts of an instance node (ABI v62): `` `celldefine``, an
/// automatic default lifetime, and the `LLG_SLANG_NET_*` code of the
/// definition's `` `default_nettype`` in bits 20-27 (0 for `none`).
pub(crate) const INSTANCE_CELL_DEFINE: u64 = 1 << 18;
pub(crate) const INSTANCE_AUTOMATIC: u64 = 1 << 19;
/// On a plain instance or a package (ABI v76): its definition, declared in
/// a compilation unit, declares no time scale, so the compilation's default
/// time scale applies (IEEE 1800-2009 3.14.2.3).
pub(crate) const INSTANCE_DEFAULT_TIME_SCALE: u64 = 1 << 28;
/// On a plain instance or a package (ABI v77): its definition, declared in
/// a compilation unit, has a time scale of its own (a timeunit or
/// timeprecision, a `` `timescale`` directive or a compilation-unit time
/// unit). Never set with [`INSTANCE_DEFAULT_TIME_SCALE`].
pub(crate) const INSTANCE_DECLARED_TIME_SCALE: u64 = 1 << 29;
pub(crate) const INSTANCE_NET_TYPE_SHIFT: u32 = 20;
pub(crate) const INSTANCE_NET_TYPE_MASK: u64 = 0xff;
/// On a typedef node: the typedef renames a built-in type keyword
/// (IEEE 1800-2009 37.23 detail 6).
pub(crate) const TYPEDEF_BUILTIN: u64 = 1 << 0;
pub(crate) const NEW_CLASS_SUPER: u64 = 1 << 0;
pub(crate) const CALL_SUPER: u64 = 1 << 0;
/// The built-in class `randomize()` method (IEEE 1800-2009 18.6.1).
pub(crate) const CALL_CLASS_RANDOMIZE: u64 = 1 << 1;
/// The scope randomize function `std::randomize()` (18.12).
pub(crate) const CALL_SCOPE_RANDOMIZE: u64 = 1 << 2;

/// Repository-owned qualifier tags stored in a statement's auxiliary field.
/// Keep these values in lockstep with the C ABI, rather than exposing Slang's
/// enum representation across the FFI boundary.
pub const SEMANTIC_UNIQUE_PRIORITY_NONE: u64 = 0;
pub const SEMANTIC_UNIQUE_PRIORITY_UNIQUE: u64 = 1;
pub const SEMANTIC_UNIQUE_PRIORITY_UNIQUE0: u64 = 2;
pub const SEMANTIC_UNIQUE_PRIORITY_PRIORITY: u64 = 3;

/// Procedural for-loop statement tag owned by the C ABI.
/// A written `begin` block; its `auxiliary`, as a `fork` block's (subkinds
/// 56-58), keeps the keyword's byte offset + 1 in its own range's file (0:
/// unknown).
pub const SEMANTIC_STMT_BLOCK: u32 = 32;
pub const SEMANTIC_STMT_FOR: u32 = 35;
/// An expression statement; its `auxiliary` holds [`EXPRESSION_STMT_VOID_CAST`].
pub const SEMANTIC_STMT_EXPRESSION: u32 = 48;
/// A statement list; as a task or function body its `auxiliary` keeps the
/// byte offset + 1, in the subroutine's file, of the token after the name,
/// or 0.
pub const SEMANTIC_STMT_LIST: u32 = 60;

/// Immediate assertion statement tags owned by the C ABI.
pub const SEMANTIC_STMT_IMMEDIATE_ASSERT: u32 = 61;
pub const SEMANTIC_STMT_IMMEDIATE_ASSUME: u32 = 62;
pub const SEMANTIC_STMT_IMMEDIATE_COVER: u32 = 63;
pub const SEMANTIC_STMT_CONCURRENT_ASSERT: u32 = 64;
pub const SEMANTIC_STMT_CONCURRENT_ASSUME: u32 = 65;
pub const SEMANTIC_STMT_CONCURRENT_COVER: u32 = 66;
pub const SEMANTIC_STMT_CONCURRENT_EXPECT: u32 = 67;
/// `cover sequence` (IEEE 1800-2009 16.15.3 counts every match).
pub const SEMANTIC_STMT_CONCURRENT_COVER_SEQUENCE: u32 = 68;
/// `randcase` (IEEE 1800-2009 18.16).
pub const SEMANTIC_STMT_RANDCASE: u32 = 69;
/// `randsequence` (IEEE 1800-2009 18.17).
pub const SEMANTIC_STMT_RANDSEQUENCE: u32 = 70;
/// `restrict property` (IEEE 1800-2009 16.15.4: not verified in simulation).
pub const SEMANTIC_STMT_CONCURRENT_RESTRICT: u32 = 71;
/// Pattern-matching case statements are tagged apart from ordinary case so
/// lowering rejects them with their source location instead of treating a
/// surviving pattern as an empty case.
pub const SEMANTIC_STMT_PATTERN_CASE: u32 = 233;
/// A checker instantiation in procedural code (IEEE 1800-2009 17.3.1);
/// [`SemanticEdgeRole::ProceduralChecker`] edges name its instances.
pub const SEMANTIC_STMT_PROCEDURAL_CHECKER: u32 = 238;

/// Conditional pattern subtype tags defined by the C ABI. Pattern nodes stay
/// in the unsupported semantic category until a consumer proves the subtype
/// is one of the bounded primitive forms.
pub const SEMANTIC_PATTERN_INVALID: u32 = 1;
pub const SEMANTIC_PATTERN_WILDCARD: u32 = 2;
pub const SEMANTIC_PATTERN_CONSTANT: u32 = 3;
pub const SEMANTIC_PATTERN_VARIABLE: u32 = 4;
pub const SEMANTIC_PATTERN_TAGGED: u32 = 5;
pub const SEMANTIC_PATTERN_STRUCTURE: u32 = 6;

pub const SEMANTIC_ASSERTION_EXPR_INVALID: u32 = 1;
pub const SEMANTIC_ASSERTION_EXPR_SIMPLE: u32 = 2;
pub const SEMANTIC_ASSERTION_EXPR_SEQUENCE_CONCAT: u32 = 3;
pub const SEMANTIC_ASSERTION_EXPR_SEQUENCE_WITH_MATCH: u32 = 4;
pub const SEMANTIC_ASSERTION_EXPR_UNARY: u32 = 5;
pub const SEMANTIC_ASSERTION_EXPR_BINARY: u32 = 6;
pub const SEMANTIC_ASSERTION_EXPR_FIRST_MATCH: u32 = 7;
pub const SEMANTIC_ASSERTION_EXPR_CLOCKING: u32 = 8;
pub const SEMANTIC_ASSERTION_EXPR_STRONG_WEAK: u32 = 9;
pub const SEMANTIC_ASSERTION_EXPR_ABORT: u32 = 10;
pub const SEMANTIC_ASSERTION_EXPR_CONDITIONAL: u32 = 11;
pub const SEMANTIC_ASSERTION_EXPR_CASE: u32 = 12;
pub const SEMANTIC_ASSERTION_EXPR_DISABLE_IFF: u32 = 13;

pub const SEMANTIC_ASSERTION_REPETITION: u64 = 1 << 0;
pub const SEMANTIC_ASSERTION_RANGE: u64 = 1 << 1;
pub const SEMANTIC_ASSERTION_STRONG: u64 = 1 << 2;
pub const SEMANTIC_ASSERTION_ABORT_REJECT: u64 = 1 << 3;
pub const SEMANTIC_ASSERTION_ABORT_SYNC: u64 = 1 << 4;
/// The assertion expression was written in parentheses (ABI v29).
pub const SEMANTIC_ASSERTION_PARENTHESIZED: u64 = 1 << 5;
pub const SEMANTIC_ASSERTION_RANGE_UNBOUNDED: u32 = u32::MAX;
pub const SEMANTIC_ASSERTION_REPEAT_CONSECUTIVE: u32 = 1;
pub const SEMANTIC_ASSERTION_REPEAT_NONCONSECUTIVE: u32 = 2;
pub const SEMANTIC_ASSERTION_REPEAT_GOTO: u32 = 3;
pub const SEMANTIC_EXPR_ASSERTION_INSTANCE: u32 = 90;
/// Expression tag for a sampled-value `@(event)` argument.
pub const SEMANTIC_EXPR_CLOCKING_EVENT: u32 = 91;
/// Expression tag for a typed tagged-union member constructor.
pub const SEMANTIC_EXPR_TAGGED_UNION: u32 = 92;
/// Expression tag for the current target value read by an overloaded update
/// ([`SemanticOperation::OverloadUpdate`]); it has no edges.
pub const SEMANTIC_EXPR_UPDATE_CURRENT: u32 = 93;
/// Expression tag for a shallow class copy `new h`; its operand edge is the
/// source handle.
pub const SEMANTIC_EXPR_COPY_CLASS: u32 = 94;
/// Expression tag for `expr dist { items }` (IEEE 1800-2009 18.5.4): LHS is
/// the expression, OPERAND[i] item i, INDEX[i] its `:=` weight and RIGHT[i]
/// its `:/` weight.
pub const SEMANTIC_EXPR_DIST: u32 = 95;
/// A later-edition `default` dist weight (auxiliary of a dist expression).
pub(crate) const DIST_DEFAULT: u64 = 1 << 0;
/// A `const'(expr)` cast (auxiliary of a conversion expression, IEEE
/// 1800-2009 6.24.1).
pub(crate) const CONVERSION_CONST: u64 = 1 << 0;
/// A `void'(call)` statement (auxiliary of an expression statement, IEEE
/// 1800-2009 13.4.1).
pub(crate) const EXPRESSION_STMT_VOID_CAST: u64 = 1 << 0;

/// Immediate assertion metadata carried in [`SemanticNode::auxiliary`].
pub const SEMANTIC_ASSERTION_DEFERRED: u64 = 1 << 0;
pub const SEMANTIC_ASSERTION_FINAL: u64 = 1 << 1;

/// Clocking metadata tags defined by the repository-owned semantic ABI.
pub const SEMANTIC_TIMING_CYCLE_DELAY: u32 = 117;
pub const SEMANTIC_TIMING_ONE_STEP_DELAY: u32 = 118;
pub const SEMANTIC_SCOPE_CLOCKING_BLOCK: u32 = 230;
/// Instance subkind of a checker instance (IEEE 1800-2009 17.3).
/// A module, interface or program instance (`LLG_SLANG_INSTANCE_SINGLE`).
pub const SEMANTIC_INSTANCE_SINGLE: u32 = 192;
pub const SEMANTIC_INSTANCE_CHECKER: u32 = 197;
/// Checker instance metadata in [`SemanticNode::auxiliary`]: instantiated
/// in procedural code, injected by `bind`, or inside another checker.
pub const CHECKER_PROCEDURAL: u64 = 1 << 0;
pub const CHECKER_BOUND: u64 = 1 << 1;
pub const CHECKER_NESTED: u64 = 1 << 2;
/// Declared in a compilation unit without a time unit declaration.
pub const CHECKER_UNIT_TIME_SCALE: u64 = 1 << 3;
/// Index bit of a [`SemanticEdgeRole::CheckerActual`] edge naming a formal's
/// default value rather than an explicit actual argument.
pub const CHECKER_ACTUAL_DEFAULT: u32 = 1 << 31;
/// Index bit of a [`SemanticEdgeRole::ForwardDeclaration`] edge whose forward
/// typedef names the `class` keyword (`typedef class c;`, IEEE 1800-2009
/// 8.25) rather than none (`typedef c;`).
pub const FORWARD_DECLARATION_CLASS: u32 = 1 << 31;
/// An anonymous program (SV 24.6): a scope whose members belong to the
/// enclosing package or compilation-unit namespace.
pub const SEMANTIC_SCOPE_ANONYMOUS_PROGRAM: u32 = 235;
pub const SEMANTIC_VARIABLE_CLOCKING: u32 = 231;
/// Local assertion variables are materialized by Slang per assertion attempt;
/// they are not members of the enclosing instance scope.
pub const SEMANTIC_VARIABLE_ASSERTION_LOCAL: u32 = 232;
/// Conditional pattern `.name` bindings are lexical temporaries rather than
/// instance signals.
pub const SEMANTIC_VARIABLE_PATTERN_BINDING: u32 = 234;
/// A specparam (V 3.11.3, SV 6.20.5), exported as a parameter node.
pub const SEMANTIC_PARAMETER_SPECPARAM: u32 = 236;
/// A `PATHPULSE$` pulse-limit specparam (14.6.1 / 30.7.1); no constant.
pub const SEMANTIC_PARAMETER_PATHPULSE: u32 = 237;
/// Auxiliary bits of a parameter node that is no pulse-limit specparam
/// (`LLG_SLANG_PARAMETER_*`): an elaboration override replaced its value.
pub const SEMANTIC_PARAMETER_OVERRIDDEN: u64 = 1 << 0;
/// The source reads the parameter's declaration, in any instance.
pub const SEMANTIC_PARAMETER_REFERENCED: u64 = 1 << 1;
/// A parameter without a declared type takes its value from a string literal.
pub const SEMANTIC_PARAMETER_STRING_LITERAL: u64 = 1 << 2;
pub const CLOCKING_BLOCK_DEFAULT: u64 = 1 << 0;
pub const CLOCKING_BLOCK_GLOBAL: u64 = 1 << 1;
pub const CLOCKING_INPUT_EDGE_SHIFT: u32 = 2;
pub const CLOCKING_OUTPUT_EDGE_SHIFT: u32 = 4;
pub const CLOCKING_VAR_OUTPUT_EDGE_SHIFT: u32 = 2;
pub const CLOCKING_EDGE_MASK: u64 = 0x3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SemanticOperation {
    None,
    Plus,
    Minus,
    Multiply,
    Divide,
    Modulo,
    Power,
    BitNot,
    BitAnd,
    BitOr,
    BitXor,
    BitNand,
    BitNor,
    BitXnor,
    LogicalNot,
    LogicalAnd,
    LogicalOr,
    LogicalImplication,
    LogicalEquivalence,
    Equal,
    NotEqual,
    CaseEqual,
    CaseNotEqual,
    WildcardEqual,
    WildcardNotEqual,
    Greater,
    GreaterEqual,
    Less,
    LessEqual,
    ShiftLeft,
    ShiftRight,
    ArithmeticShiftLeft,
    ArithmeticShiftRight,
    PreIncrement,
    PreDecrement,
    PostIncrement,
    PostDecrement,
    Concat,
    Replicate,
    Conditional,
    StreamLeft,
    StreamRight,
    Assign,
    Inside,
    AssignmentPattern,
    MinTypMax,
    MultiAssignmentPattern,
    List,
    AssertionAnd,
    AssertionOr,
    AssertionIntersect,
    AssertionThroughout,
    AssertionWithin,
    AssertionIff,
    AssertionUntil,
    AssertionSUntil,
    AssertionUntilWith,
    AssertionSUntilWith,
    AssertionImplies,
    AssertionOverlappedImplies,
    AssertionNonOverlappedImplies,
    AssertionOverlappedFollowedBy,
    AssertionNonOverlappedFollowedBy,
    AssertionNot,
    AssertionNextTime,
    AssertionSNextTime,
    AssertionAlways,
    AssertionSAlways,
    AssertionEventually,
    AssertionSEventually,
    /// An overloaded compound assignment or increment whose target is bound
    /// once (IEEE 1800-2009 11.11); it yields the assigned value.
    OverloadUpdate,
    /// The postfix form of [`Self::OverloadUpdate`]; it yields the target's
    /// previous value.
    OverloadPostUpdate,
}

/// Exact source time scale attached by Slang to a definition or instance,
/// or the default time scale of a compilation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SemanticTimeScale {
    pub unit: SemanticTimeUnit,
    pub magnitude: u32,
    pub precision_unit: SemanticTimeUnit,
    pub precision_magnitude: u32,
}

impl SemanticTimeScale {
    /// llg's time scale for design elements that declare none when no
    /// `--timescale` is given: 1ns/1ps (IEEE 1800-2009 3.14.2.3 leaves the
    /// default to the tool; decision F2-D3).
    pub const DEFAULT: Self = Self {
        unit: SemanticTimeUnit::Nanoseconds,
        magnitude: 1,
        precision_unit: SemanticTimeUnit::Picoseconds,
        precision_magnitude: 1,
    };

    /// The power of ten, in seconds, of the unit (`false`) or the
    /// precision (`true`); `1ns` is -9, `100ps` is -10.
    pub fn exponent(self, precision: bool) -> i32 {
        let (unit, magnitude) = if precision {
            (self.precision_unit, self.precision_magnitude)
        } else {
            (self.unit, self.magnitude)
        };
        unit.exponent()
            + match magnitude {
                10 => 1,
                100 => 2,
                _ => 0,
            }
    }

    #[cfg(test)]
    fn raw_codes(self) -> [u32; 4] {
        let raw = self.raw();
        [
            raw.unit,
            raw.magnitude,
            raw.precision_unit,
            raw.precision_magnitude,
        ]
    }

    fn raw(self) -> RawTimeScale {
        RawTimeScale {
            unit: self.unit.code(),
            magnitude: self.magnitude,
            precision_unit: self.precision_unit.code(),
            precision_magnitude: self.precision_magnitude,
        }
    }
}

impl fmt::Display for SemanticTimeScale {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}{}/{}{}",
            self.magnitude,
            self.unit.suffix(),
            self.precision_magnitude,
            self.precision_unit.suffix()
        )
    }
}

impl str::FromStr for SemanticTimeScale {
    type Err = String;

    /// Parse `<unit>/<precision>` as the arguments of a `` `timescale``
    /// directive (IEEE 1800-2009 22.7): each an integer 1, 10 or 100 and a
    /// unit s, ms, us, ns, ps or fs, with optional blanks between the parts,
    /// and a precision not coarser than the unit (3.14).
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let invalid = || {
            format!(
                "invalid time scale `{value}` (expected <unit>/<precision>, each 1, 10 or 100 \
                 followed by s, ms, us, ns, ps or fs, e.g. 1ns/1ps)"
            )
        };
        let (unit_text, precision_text) = value.split_once('/').ok_or_else(invalid)?;
        let part = |text: &str| -> Option<(SemanticTimeUnit, u32)> {
            let text = text.trim_matches([' ', '\t']);
            let digits = text.find(|c: char| !c.is_ascii_digit())?;
            let magnitude = match &text[..digits] {
                "1" => 1,
                "10" => 10,
                "100" => 100,
                _ => return None,
            };
            let unit = match text[digits..].trim_start_matches([' ', '\t']) {
                "s" => SemanticTimeUnit::Seconds,
                "ms" => SemanticTimeUnit::Milliseconds,
                "us" => SemanticTimeUnit::Microseconds,
                "ns" => SemanticTimeUnit::Nanoseconds,
                "ps" => SemanticTimeUnit::Picoseconds,
                "fs" => SemanticTimeUnit::Femtoseconds,
                _ => return None,
            };
            Some((unit, magnitude))
        };
        let (unit, magnitude) = part(unit_text).ok_or_else(invalid)?;
        let (precision_unit, precision_magnitude) = part(precision_text).ok_or_else(invalid)?;
        let scale = Self {
            unit,
            magnitude,
            precision_unit,
            precision_magnitude,
        };
        if scale.exponent(true) > scale.exponent(false) {
            return Err(format!(
                "invalid time scale `{value}`: the precision {precision_magnitude}{} is coarser \
                 than the unit {magnitude}{}",
                precision_unit.suffix(),
                unit.suffix()
            ));
        }
        Ok(scale)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SemanticTimeUnit {
    Seconds,
    Milliseconds,
    Microseconds,
    Nanoseconds,
    Picoseconds,
    Femtoseconds,
}

impl SemanticTimeUnit {
    /// The power of ten of the unit in seconds.
    pub fn exponent(self) -> i32 {
        match self {
            Self::Seconds => 0,
            Self::Milliseconds => -3,
            Self::Microseconds => -6,
            Self::Nanoseconds => -9,
            Self::Picoseconds => -12,
            Self::Femtoseconds => -15,
        }
    }

    /// The unit as written in a time literal (IEEE 1800-2009 3.14.1).
    pub fn suffix(self) -> &'static str {
        match self {
            Self::Seconds => "s",
            Self::Milliseconds => "ms",
            Self::Microseconds => "us",
            Self::Nanoseconds => "ns",
            Self::Picoseconds => "ps",
            Self::Femtoseconds => "fs",
        }
    }

    /// The `LLG_SLANG_TIME_UNIT_*` code.
    fn code(self) -> u32 {
        match self {
            Self::Seconds => 1,
            Self::Milliseconds => 2,
            Self::Microseconds => 3,
            Self::Nanoseconds => 4,
            Self::Picoseconds => 5,
            Self::Femtoseconds => 6,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SemanticDefinitionKind {
    Module,
    Interface,
    Program,
}

/// Meaning of one relationship in the flat semantic graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SemanticEdgeRole {
    Child,
    HighConnection,
    LowConnection,
    Initializer,
    Lhs,
    Rhs,
    Condition,
    Then,
    Else,
    Body,
    Operand,
    Index,
    Left,
    Right,
    Base,
    Width,
    Delay,
    Event,
    Argument,
    Receiver,
    Callee,
    Actual,
    DefaultValue,
    CaseItem,
    CaseExpression,
    Branch,
    Increment,
    Declaration,
    Reference,
    SourceIdentity,
    ReturnOwner,
    AliasNet,
    PropertySpec,
    Clocking,
    AssertionFormal,
    AssertionActual,
    BaseConstructor,
    /// Optional pattern belonging to the condition at the same clause index.
    ConditionPattern,
    /// `default disable iff` condition inferred for a concurrent assertion
    /// statement (IEEE 1800-2009 16.16); one expression node may be named by
    /// every assertion it covers.
    DefaultDisable,
    /// A randsequence rule's `:=` weight (IEEE 1800-2009 18.17.1).
    Weight,
    /// A randsequence rule's `rand join` expression (18.17.5).
    RandJoin,
    /// The typedef declaration a declared type names (IEEE 1800-2009
    /// 37.23); the index counts the dimensions declared above it.
    Typedef,
    /// From a checker instance to a body expression that a formal
    /// reference expanded to (IEEE 1800-2009 17.3); the index has
    /// [`CHECKER_ACTUAL_DEFAULT`] set for a formal's default value.
    CheckerActual,
    /// From a procedural checker statement to each checker instance it
    /// instantiates (IEEE 1800-2009 17.3.1); the index is the ordinal.
    ProceduralChecker,
    /// From an import declaration to each package item a name reference
    /// resolved through it (IEEE 1800-2009 26.3, 37.12 detail 4); the index
    /// is the ordinal.
    Imported,
    /// From a member access through a virtual interface (IEEE 1800-2009
    /// 25.9) to each scope between the handle's interface and a member that
    /// is, or lies in, a nested interface instance, outermost first; the
    /// index is the ordinal.
    VirtualInterfaceScope,
    /// From a class or generic class definition to each forward typedef
    /// that names it (IEEE 1800-2009 6.18, 8.25), in declaration order; the
    /// index is the ordinal, with [`FORWARD_DECLARATION_CLASS`] set for
    /// `typedef class c;`.
    ForwardDeclaration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticEdge {
    pub role: SemanticEdgeRole,
    pub index: u32,
    pub target_id: u64,
    /// SequenceConcat delay metadata, when this edge is a sequence element.
    /// Boxed because it is rare: the edge table is one of the largest.
    pub sequence_delay: Option<Box<SemanticSequenceRange>>,
}

/// A checked inclusive sequence cycle range. `None` for `max` means the
/// frontend supplied an unbounded upper endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemanticSequenceRange {
    pub min: u32,
    pub max: Option<u32>,
}

/// Immutable text shared by every semantic node with the same spelling.
///
/// A design repeats few distinct node names and Slang kind spellings across
/// many nodes, so the capture receiver interns them: each node holds a
/// reference-counted view instead of its own allocation. It reads like a
/// `str` (`Deref`, comparisons with `str`/`String`, `Display`).
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SemanticText(Arc<str>);

impl SemanticText {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for SemanticText {
    fn default() -> Self {
        Self(Arc::from(""))
    }
}

impl std::ops::Deref for SemanticText {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for SemanticText {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl std::borrow::Borrow<str> for SemanticText {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl From<&str> for SemanticText {
    fn from(value: &str) -> Self {
        Self(Arc::from(value))
    }
}

impl From<String> for SemanticText {
    fn from(value: String) -> Self {
        Self(Arc::from(value))
    }
}

impl PartialEq<str> for SemanticText {
    fn eq(&self, other: &str) -> bool {
        &*self.0 == other
    }
}

impl PartialEq<&str> for SemanticText {
    fn eq(&self, other: &&str) -> bool {
        &*self.0 == *other
    }
}

impl PartialEq<String> for SemanticText {
    fn eq(&self, other: &String) -> bool {
        *self.0 == **other
    }
}

impl PartialEq<SemanticText> for str {
    fn eq(&self, other: &SemanticText) -> bool {
        self == &*other.0
    }
}

impl PartialEq<SemanticText> for &str {
    fn eq(&self, other: &SemanticText) -> bool {
        *self == &*other.0
    }
}

impl PartialEq<SemanticText> for String {
    fn eq(&self, other: &SemanticText) -> bool {
        **self == *other.0
    }
}

impl fmt::Debug for SemanticText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&*self.0, formatter)
    }
}

impl fmt::Display for SemanticText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&*self.0, formatter)
    }
}

/// One node in the bounded, owned elaborated semantic graph. Nodes are compact: boolean
/// attributes sit in one [`SemanticFlags`] word, references are `u32` with a sentinel for
/// "absent" (tables stay below `u32::MAX`), and rare attributes sit behind a box. Read fields
/// through the same-named accessors, which return the logical `u64`/`Option` values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticNode {
    pub id: u64,
    parent_id: CompactId,
    pub kind: SemanticKind,
    /// Repository-owned subtype tag defined by the C ABI.
    pub subkind: u32,
    pub operation: SemanticOperation,
    /// Boolean attributes; read them through the named accessors
    /// (`is_bad()`, `is_top()`, ...).
    pub flags: SemanticFlags,
    pub definition_kind: Option<SemanticDefinitionKind>,
    /// Symbol/expression name; a time literal carries its exact expanded token.
    pub name: SemanticText,
    /// Exact Slang kind spelling, retained for unsupported constructs.
    pub detail: SemanticText,
    pub definition_name: SemanticText,
    pub range: Option<SourceRange>,
    type_id: CompactId,
    constant_id: CompactId,
    target_id: CompactId,
    edge_start: u32,
    edge_count: u32,
    time_scale: Option<Box<SemanticTimeScale>>,
    pub strength0: SemanticDriveStrength,
    pub strength1: SemanticDriveStrength,
    /// Kind-specific scalar metadata. Streaming expressions store their exact
    /// Slang slice size; variables store their resolved lifetime tag;
    /// conditional/case statements store a `SEMANTIC_UNIQUE_PRIORITY_*` tag;
    /// a primitive instance array element stores the array's element count
    /// (bits 32-63) and its least-significant-first slice (bits 0-31);
    /// block statements and subroutine body lists store keyword offsets
    /// ([`SEMANTIC_STMT_BLOCK`], [`SEMANTIC_STMT_LIST`]).
    pub auxiliary: u64,
    assertion: Option<Box<AssertionMetadata>>,
}

/// Assertion sequence repetition/range metadata copied from Slang; only
/// assertion nodes carry non-default values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AssertionMetadata {
    range_min: u32,
    range_max: Option<u32>,
    repetition_kind: u32,
}

/// A `u32` table reference where `u32::MAX` means "absent".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CompactId(u32);

impl CompactId {
    const ABSENT: CompactId = CompactId(u32::MAX);

    /// Pack a checked reference; `label` names it in the error.
    fn pack(id: Option<u64>, label: &str) -> Result<CompactId, SlangError> {
        match id {
            None => Ok(Self::ABSENT),
            Some(id) => u32::try_from(id)
                .ok()
                .filter(|id| *id != u32::MAX)
                .map(CompactId)
                .ok_or_else(|| {
                    invalid_native(format!(
                        "semantic node {label} exceeds the compact id range"
                    ))
                }),
        }
    }

    fn saturating(id: Option<u64>) -> CompactId {
        id.map_or(Self::ABSENT, |id| {
            CompactId(u32::try_from(id).map_or(u32::MAX - 1, |id| id.min(u32::MAX - 1)))
        })
    }

    #[inline]
    fn get(self) -> Option<u64> {
        (self != Self::ABSENT).then_some(u64::from(self.0))
    }
}

impl SemanticNode {
    /// The parent node's ID, absent for roots.
    #[inline]
    pub fn parent_id(&self) -> Option<u64> {
        self.parent_id.get()
    }

    /// The node's type-table ID.
    #[inline]
    pub fn type_id(&self) -> Option<u64> {
        self.type_id.get()
    }

    /// The node's constant-table ID.
    #[inline]
    pub fn constant_id(&self) -> Option<u64> {
        self.constant_id.get()
    }

    /// The node this one resolves to (declaration, definition, primitive).
    #[inline]
    pub fn target_id(&self) -> Option<u64> {
        self.target_id.get()
    }

    /// First position of this node's window in the edge table.
    #[inline]
    pub fn edge_start(&self) -> u64 {
        u64::from(self.edge_start)
    }

    /// Length of this node's window in the edge table.
    #[inline]
    pub fn edge_count(&self) -> u64 {
        u64::from(self.edge_count)
    }

    /// Replace the parent reference; see [`SemanticNode::set_target_id`].
    #[doc(hidden)]
    pub fn set_parent_id(&mut self, id: Option<u64>) {
        self.parent_id = CompactId::saturating(id);
    }

    /// Replace the type reference; see [`SemanticNode::set_target_id`].
    #[doc(hidden)]
    pub fn set_type_id(&mut self, id: Option<u64>) {
        self.type_id = CompactId::saturating(id);
    }

    /// Replace the constant reference; see [`SemanticNode::set_target_id`].
    #[doc(hidden)]
    pub fn set_constant_id(&mut self, id: Option<u64>) {
        self.constant_id = CompactId::saturating(id);
    }

    /// Replace the target reference. Test support for corrupting a snapshot:
    /// an ID beyond the compact range saturates to `u32::MAX - 1`, which no
    /// bounded table contains, so it stays a reference to a missing record.
    #[doc(hidden)]
    pub fn set_target_id(&mut self, id: Option<u64>) {
        self.target_id = CompactId::saturating(id);
    }

    /// Source time scale of a definition or instance.
    #[inline]
    pub fn time_scale(&self) -> Option<SemanticTimeScale> {
        self.time_scale.as_deref().copied()
    }

    /// Minimum cycle count of an assertion sequence repetition or range.
    #[inline]
    pub fn assertion_range_min(&self) -> u32 {
        self.assertion.as_ref().map_or(0, |meta| meta.range_min)
    }

    /// Maximum cycle count, `None` when unbounded or not applicable.
    #[inline]
    pub fn assertion_range_max(&self) -> Option<u32> {
        self.assertion.as_ref().and_then(|meta| meta.range_max)
    }

    /// Repetition kind tag of an assertion sequence.
    #[inline]
    pub fn assertion_repetition_kind(&self) -> u32 {
        self.assertion
            .as_ref()
            .map_or(0, |meta| meta.repetition_kind)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticDriveStrength {
    Unspecified,
    Supply,
    Strong,
    Pull,
    Weak,
    HighZ,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LexicalKind {
    Unknown,
    Module,
    Interface,
    Program,
    Package,
    Class,
    Struct,
    Union,
    Enum,
    EnumMember,
    TypeAlias,
    Parameter,
    Port,
    Variable,
    Net,
    Function,
    Task,
    Method,
    Macro,
    Keyword,
    String,
    Number,
    Operator,
    Identifier,
    Genvar,
    /// A system task or function, or built-in method, name. It has no
    /// semantic target.
    SystemSubroutine,
    /// A named statement block, labeled statement or generate block name:
    /// its declaration, an end label, or a reference bound to the block.
    Block,
    /// A type parameter's declaration or a reference bound to it.
    TypeParameter,
    /// A struct or union member or a class property: its declaration or a
    /// reference bound to it.
    Field,
    /// A formal argument of a `` `define ``: its name in the formal list
    /// (role `Declaration`) or a body token that spells it.
    MacroFormal,
    /// The name of an attribute instance, which no declaration introduces.
    Attribute,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LexicalRole {
    None,
    Declaration,
    Reference,
    ConnectionLabel,
    Keyword,
    ConnectionActual,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LexicalToken {
    pub range: Option<SourceRange>,
    pub kind: LexicalKind,
    pub role: LexicalRole,
    pub is_missing: bool,
    pub is_skipped: bool,
    pub is_macro_expansion: bool,
    /// Token belongs to a preprocessor directive, not its expansion at a use site.
    pub is_directive: bool,
    /// Resolved compilation-unit value is declared after this reference,
    /// using native compilation-unit order across includes and source buffers.
    pub is_unit_forward_reference: bool,
    /// Keyword is control flow at this syntax position (a case item
    /// `default`, an if/case `unique`/`unique0`/`priority`, a disable
    /// statement's `disable`); other uses of the same keyword leave it false.
    pub is_control_flow: bool,
    /// Macro-expanded token whose text is written in the actual arguments of
    /// the outermost macro usage (always with `is_macro_expansion`): `range`
    /// is the written argument text and the kind and binding are its own.
    /// Other expanded tokens come from a macro body and span the use site.
    pub is_macro_argument: bool,
    pub semantic_id: Option<u64>,
    pub text: String,
}

/// One row of a user-defined primitive table, as the frontend kept it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UdpRow {
    /// Input fields in primitive port order, in Slang's lower-case
    /// normalization: one character per level or shorthand edge field
    /// (`0 1 x ? b r f p n *`) and `(vw)` for an explicit transition.
    pub inputs: String,
    /// Current-state field of a sequential row (`0 1 x ? b`), when present.
    pub state: Option<u8>,
    /// Output (combinational) or next-state (sequential) field: `0 1 x -`.
    pub output: u8,
    pub edge_sensitive: bool,
    /// Source text of the table entry, when the frontend could pair it.
    pub range: Option<SourceRange>,
}

/// One owned user-defined primitive table, combinational or sequential.
///
/// Tables of a primitive with frontend errors are still delivered so that
/// the frontend's own diagnostics are reported; their rows may then contain
/// symbols that consumers must reject before use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UdpTable {
    /// Semantic-node ID of the primitive declaration.
    pub primitive_id: u64,
    pub name: String,
    pub input_count: u32,
    /// The declaration's output is `reg` (IEEE 1364-2001 8.1.2).
    pub sequential: bool,
    /// Start value of a sequential output (`0`, `1` or `x`), when declared.
    pub initial: Option<u8>,
    pub rows: Vec<UdpRow>,
}

/// One attribute instance of a captured owner (`LlgSlangAttribute`): the
/// owner's semantic node, the value's constant and the attribute's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attribute {
    pub owner_id: u64,
    pub constant_id: u64,
    pub range: Option<SourceRange>,
    pub name: String,
    /// The value was written as a string literal.
    pub string: bool,
}

/// What one lexical token names when its `semantic_id` cannot say
/// (`LlgSlangLexicalTarget`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LexicalTargetRef {
    /// A semantic node.
    Semantic(u64),
    /// A declaration token without a semantic node, by its index in
    /// [`Snapshot::lexical_tokens`].
    Token(usize),
}

/// One target of the lexical token at `token`, an index in
/// [`Snapshot::lexical_tokens`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LexicalTarget {
    pub token: usize,
    pub target: LexicalTargetRef,
}

/// A `` `define `` directive that took effect (`LlgSlangMacroDefinition`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MacroDefinition {
    /// The name in the directive.
    pub name: SourceRange,
    /// The directive, from its grave accent to the end of `body`.
    pub range: SourceRange,
    /// The replacement text; empty at the end of `range` without one.
    pub body: SourceRange,
    /// The directive has a formal argument list.
    pub function_like: bool,
}

/// How a written macro name is used (`LLG_SLANG_MACRO_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MacroReferenceKind {
    /// `` `NAME ``.
    Use,
    /// The operand of `` `ifdef ``, `` `ifndef `` or `` `elsif ``.
    Test,
    /// The operand of `` `undef ``.
    Undef,
}

/// One resolution of a written macro name (`LlgSlangMacroReference`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MacroReference {
    pub range: SourceRange,
    pub kind: MacroReferenceKind,
    /// Index in [`Snapshot::macro_definitions`]; `None` for a predefined
    /// macro, which has no source.
    pub definition: Option<usize>,
}

/// An `` `include `` directive the preprocessor resolved (`LlgSlangInclude`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Include {
    /// The written path with its delimiters.
    pub operand: SourceRange,
    /// [`File::id`] of the included file.
    pub file_id: u64,
}

/// The text of a module, interface, program, package, class, function or task
/// declaration (`LlgSlangDeclarationExtent`), captured for the editor only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeclarationExtent {
    /// The declared name, where its semantic node's range starts.
    pub name: SourceRange,
    /// The whole declaration, in the file of the name.
    pub range: SourceRange,
}

/// Source library recorded for one elaborated instance, package or
/// compilation-unit semantic node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceLibraryBinding {
    pub semantic_id: u64,
    pub library: String,
    /// `library.config` name of the configuration that controls the binding
    /// of an instance (IEEE 1800-2009 33.7 `vpiConfig`), if one does.
    pub config: Option<String>,
}

/// Logical position that one `` `line`` directive gives the physical lines
/// of an admitted file, starting at `physical_offset` (the first mapped line)
/// and advancing one logical line per physical line until the next record of
/// the same file. The values are the frontend's own mapped `` `__LINE__`` /
/// `` `__FILE__`` at that offset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineDirective {
    pub file_id: u64,
    pub physical_offset: u64,
    pub logical_line: u64,
    pub logical_file: String,
}

/// One later-grammar form found by the native IEEE 1364-2001 syntax profile
/// in the parsed, macro-expanded syntax trees. `range` is the physical range,
/// the expansion's use site for a macro-built form; `label` names the form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditionFinding {
    pub range: SourceRange,
    pub label: String,
}

/// Native cap on [`EditionFinding`] records; mirrors
/// `LLG_SLANG_MAX_EDITION_FINDINGS`.
pub const MAX_EDITION_FINDINGS: u64 = 4096;

/// What a protected envelope holds (IEEE 1800-2009 34.2); mirrors
/// `LLG_SLANG_PROTECT_*` kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProtectedEnvelopeKind {
    /// `begin_protected ... end_protected` or Verilog-XL `` `protected ``:
    /// encrypted content the frontend skipped.
    Decryption,
    /// `begin ... end` or Verilog-XL `` `protect ``: plaintext an encrypting
    /// tool would protect, parsed as ordinary source.
    Encryption,
}

/// One protected envelope of the compiled sources (`LlgSlangProtectedEnvelope`).
/// `range` runs from the opening directive to the end of the closing one, or
/// to the end of the file when `unterminated`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProtectedEnvelope {
    pub range: SourceRange,
    /// Declared-name range of the innermost module, interface, program or
    /// package declaration holding the envelope (the range of that
    /// definition's semantic node); `None` outside every declaration. An
    /// envelope directly after a declaration whose end keyword is missing
    /// belongs to that declaration.
    pub scope: Option<SourceRange>,
    pub kind: ProtectedEnvelopeKind,
    /// Verilog-XL directive form (`` `protected ``/`` `protect ``).
    pub legacy: bool,
    /// No matching closing directive before the end of the file.
    pub unterminated: bool,
}

/// The kind of declaration an FSM pragma comment is bound to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FsmDeclaratorKind {
    /// A data, net or port declaration (`LLG_SLANG_FSM_SIGNAL_DECLARATOR`).
    Signal,
    /// A parameter or localparam declaration
    /// (`LLG_SLANG_FSM_PARAMETER_DECLARATOR`).
    Parameter,
}

/// The declarator an FSM pragma comment is bound to: the comment is trivia
/// of the first declarator name of its declaration, and the declaration
/// yields one record per declarator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FsmPragmaDeclarator {
    pub kind: FsmDeclaratorKind,
    /// The declarator's name range (the range of its semantic nodes).
    pub name: SourceRange,
    /// The declarator's position in its declaration, from 0.
    pub ordinal: u32,
}

/// One FSM recognition pragma comment (IEEE 1800-2009 40.4;
/// `LlgSlangFsmPragma` of kind `LLG_SLANG_FSM_PRAGMA`): a comment whose text
/// starts with the word `tool`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsmPragma {
    /// The whole comment.
    pub range: SourceRange,
    /// Declared-name range of the innermost module, interface or program
    /// declaration holding the comment; `None` outside every one.
    pub scope: Option<SourceRange>,
    pub line_comment: bool,
    pub declarator: Option<FsmPragmaDeclarator>,
    /// The comment text between its delimiters, as written.
    pub text: String,
}

/// One elaborated instance (`instance` is its semantic node ID) of the
/// declaration whose declared-name range is `scope`, which holds FSM
/// pragmas (`LLG_SLANG_FSM_INSTANCE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FsmPragmaInstance {
    pub scope: SourceRange,
    pub instance: u64,
}

/// Fully owned observations from one Slang compilation.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    flags: u32,
    /// Complete compilation language policy recorded by the native bridge.
    pub edition: LanguageEdition,
    /// Compilation-unit grouping selected for this snapshot.
    pub compilation_unit_mode: CompilationUnitMode,
    /// The `min:typ:max` selection the frontend evaluated with.
    pub delay_selection: DelaySelection,
    /// The default time scale the compile request gave the frontend; `None`
    /// is the built-in [`SemanticTimeScale::DEFAULT`].
    pub default_time_scale: Option<SemanticTimeScale>,
    pub files: Vec<File>,
    pub diagnostics: Vec<Diagnostic>,
    pub instances: Vec<Instance>,
    pub parameters: Vec<Parameter>,
    pub types: Vec<Type>,
    pub constants: Vec<Constant>,
    pub semantic_nodes: Vec<SemanticNode>,
    pub semantic_edges: Vec<SemanticEdge>,
    pub lexical_tokens: Vec<LexicalToken>,
    pub type_ranges: Vec<TypeRange>,
    pub type_members: Vec<TypeMember>,
    pub udp_tables: Vec<UdpTable>,
    /// At most one source library per semantic node, in capture order.
    pub source_libraries: Vec<SourceLibraryBinding>,
    /// `` `line`` mappings sorted by file and physical offset, one per
    /// distinct mapped line start.
    pub line_directives: Vec<LineDirective>,
    /// Syntax-profile findings of a Verilog-2001 compilation, in capture
    /// order; empty for every other edition.
    pub edition_findings: Vec<EditionFinding>,
    /// Protected envelopes sorted by file and start offset, one per opening
    /// directive.
    pub protected_envelopes: Vec<ProtectedEnvelope>,
    /// FSM pragma comments sorted by file, comment start and declarator
    /// ordinal (IEEE 1800-2009 40.4).
    pub fsm_pragmas: Vec<FsmPragma>,
    /// The elaborated instances of every declaration that holds an FSM
    /// pragma, in capture order.
    pub fsm_instances: Vec<FsmPragmaInstance>,
    /// Attribute instances (IEEE 1800-2009 5.12) by owner, each owner's in
    /// source order.
    pub attributes: Vec<Attribute>,
    /// Targets of lexical tokens that their `semantic_id` cannot name, sorted
    /// by token.
    pub lexical_targets: Vec<LexicalTarget>,
    /// The effective `` `define `` directives, one per written directive.
    pub macro_definitions: Vec<MacroDefinition>,
    /// Resolved macro names, sorted by range and distinct; a name with
    /// several resolutions has one record each.
    pub macro_references: Vec<MacroReference>,
    /// Resolved `` `include `` operands, sorted by operand and distinct.
    pub includes: Vec<Include>,
    /// Declaration texts of an editor compile, sorted by name, then range,
    /// and distinct. Empty otherwise.
    pub declaration_extents: Vec<DeclarationExtent>,
}

impl Snapshot {
    /// Slang's authoritative compilation-error flag.
    pub fn has_errors(&self) -> bool {
        self.flags & SNAPSHOT_HAS_ERRORS != 0
    }

    pub fn analysis_ran(&self) -> bool {
        self.flags & SNAPSHOT_ANALYSIS_RAN != 0
    }

    pub fn edition(&self) -> LanguageEdition {
        self.edition
    }

    /// The type whose identity is `id`. Type identities are dense table
    /// indices (the capture stream rejects any other), so this is an index,
    /// never a search of the table.
    pub fn type_by_id(&self, id: u64) -> Option<&Type> {
        crate::work::count(crate::work::Work::TypeSteps, 1);
        self.types.get(usize::try_from(id).ok()?)
    }
}

// The remaining declarations exactly mirror `src/wrapper/slang_c_api.h`.
#[repr(C)]
#[derive(Clone, Copy)]
struct RawString {
    data: *const u8,
    len: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawSource {
    name: RawString,
    text: RawString,
    macro_file_name: RawString,
    flags: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawLibrarySource {
    name: RawString,
    text: RawString,
    library: RawString,
    macro_file_name: RawString,
    flags: u32,
    reserved: u32,
}

#[repr(C)]
struct RawLibraryIncludeDir {
    library: RawString,
    path: RawString,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawDefine {
    name: RawString,
    value: RawString,
    has_value: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawLimits {
    max_sources: u64,
    max_source_bytes: u64,
    max_diagnostics: u64,
    max_instances: u64,
    max_parameters: u64,
    max_types: u64,
    max_value_bits: u64,
    max_related_diagnostics: u64,
    max_output_bytes: u64,
    max_semantic_nodes: u64,
    max_semantic_edges: u64,
    max_lexical_tokens: u64,
    max_type_ranges: u64,
    max_type_members: u64,
    max_constants: u64,
}

#[repr(C)]
struct RawCompileRequest {
    abi_version: u32,
    flags: u32,
    sources: *const RawSource,
    source_count: u64,
    defines: *const RawDefine,
    define_count: u64,
    top_modules: *const RawString,
    top_module_count: u64,
    include_dirs: *const RawString,
    include_dir_count: u64,
    parameter_overrides: *const RawDefine,
    parameter_override_count: u64,
    system_subroutines: *const RawString,
    system_subroutine_count: u64,
    library_sources: *const RawLibrarySource,
    library_source_count: u64,
    library_include_dirs: *const RawLibraryIncludeDir,
    library_include_dir_count: u64,
    library_order: *const RawString,
    library_order_count: u64,
    default_library: RawString,
    default_library_present: u32,
    max_nesting_depth: u32,
    limits: RawLimits,
    default_time_scale: RawTimeScale,
    cancelled: Option<unsafe extern "C" fn(*const c_void) -> u32>,
    cancel_context: *const c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawTimeScale {
    unit: u32,
    magnitude: u32,
    precision_unit: u32,
    precision_magnitude: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawRange {
    file_id: u64,
    start: u64,
    end: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawFile {
    id: u64,
    name: RawString,
    byte_len: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawDiagnostic {
    provider: u32,
    severity: u32,
    subsystem: u32,
    code: u32,
    name: RawString,
    option_name: RawString,
    message: RawString,
    primary: RawRange,
    related_start: u64,
    related_count: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawRelatedDiagnostic {
    range: RawRange,
    message: RawString,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawInstance {
    id: u64,
    parent_id: u64,
    kind: u32,
    reserved: u32,
    name: RawString,
    definition_name: RawString,
    declaration: RawRange,
    parameter_start: u64,
    parameter_count: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawType {
    id: u64,
    kind: u32,
    flags: u32,
    bit_width: u64,
    display_name: RawString,
    element_type_id: u64,
    index_type_id: u64,
    range_start: u64,
    range_count: u64,
    member_start: u64,
    member_count: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawTypeRange {
    left: i64,
    right: i64,
    kind: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawTypeMember {
    name: RawString,
    type_id: u64,
    bit_offset: u64,
    bit_width: u64,
    initializer_constant_id: u64,
    typedef_id: u64,
    typedef_depth: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawUdpTable {
    primitive_id: u64,
    input_count: u32,
    initial_value: u32,
    row_start: u64,
    row_count: u64,
    name: RawString,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawSourceLibrary {
    semantic_id: u64,
    library: RawString,
    config: RawString,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawLineDirective {
    file_id: u64,
    physical_offset: u64,
    logical_line: u64,
    logical_file: RawString,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawEditionFinding {
    range: RawRange,
    label: RawString,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawProtectedEnvelope {
    range: RawRange,
    scope: RawRange,
    kind: u32,
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawAttribute {
    owner_id: u64,
    constant_id: u64,
    range: RawRange,
    flags: u32,
    reserved: u32,
    name: RawString,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawLexicalTarget {
    token_index: u64,
    semantic_id: u64,
    target_token: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawMacroDefinition {
    name: RawRange,
    range: RawRange,
    body: RawRange,
    flags: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawMacroReference {
    range: RawRange,
    definition_id: u64,
    kind: u32,
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawInclude {
    operand: RawRange,
    file_id: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawDeclarationExtent {
    name: RawRange,
    range: RawRange,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawFsmPragma {
    range: RawRange,
    scope: RawRange,
    declarator: RawRange,
    instance_id: u64,
    kind: u32,
    flags: u32,
    ordinal: u32,
    reserved: u32,
    text: RawString,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawUdpRow {
    inputs: RawString,
    state: u32,
    output: u32,
    flags: u32,
    reserved: u32,
    range: RawRange,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawConstant {
    kind: u32,
    is_signed: u32,
    bit_width: u64,
    value_word_start: u64,
    unknown_word_start: u64,
    word_count: u64,
    real_bits: u64,
    text: RawString,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawParameter {
    owner_instance_id: u64,
    kind: u32,
    flags: u32,
    name: RawString,
    declaration: RawRange,
    type_id: u64,
    constant_id: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawSemanticNode {
    id: u64,
    parent_id: u64,
    kind: u32,
    subkind: u32,
    operation: u32,
    flags: u32,
    name: RawString,
    detail: RawString,
    definition_name: RawString,
    range: RawRange,
    type_id: u64,
    constant_id: u64,
    target_id: u64,
    edge_start: u64,
    edge_count: u64,
    time_unit: u32,
    time_unit_magnitude: u32,
    time_precision_unit: u32,
    time_precision_magnitude: u32,
    strength0: u32,
    strength1: u32,
    auxiliary: u64,
    assertion_range_min: u32,
    assertion_range_max: u32,
    assertion_repetition_kind: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawSemanticEdge {
    role: u32,
    index: u32,
    target_id: u64,
    sequence_delay_valid: u32,
    sequence_delay_min: u32,
    sequence_delay_max: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawLexicalToken {
    range: RawRange,
    kind: u32,
    role: u32,
    flags: u32,
    reserved: u32,
    semantic_id: u64,
    text: RawString,
}

/// Mirrors `LlgSlangStreamHeader`.
#[repr(C)]
struct RawStreamHeader {
    abi_version: u32,
    flags: u32,
    file_count: u64,
    related_diagnostic_count: u64,
    diagnostic_count: u64,
    value_word_count: u64,
    constant_count: u64,
    type_range_count: u64,
    type_member_count: u64,
    type_count: u64,
    parameter_count: u64,
    instance_count: u64,
    semantic_edge_count: u64,
    semantic_node_count: u64,
    udp_row_count: u64,
    udp_table_count: u64,
    lexical_token_count: u64,
    source_library_count: u64,
    line_directive_count: u64,
    edition_finding_count: u64,
    protected_envelope_count: u64,
    fsm_pragma_count: u64,
    attribute_count: u64,
    lexical_target_count: u64,
    macro_definition_count: u64,
    macro_reference_count: u64,
    include_count: u64,
    declaration_extent_count: u64,
}

type RawBatch<T> = unsafe extern "C" fn(*mut std::ffi::c_void, *const T, u64) -> u32;

/// Mirrors `LlgSlangSink`.
#[repr(C)]
struct RawSink {
    context: *mut std::ffi::c_void,
    begin: unsafe extern "C" fn(*mut std::ffi::c_void, *const RawStreamHeader) -> u32,
    files: RawBatch<RawFile>,
    related_diagnostics: RawBatch<RawRelatedDiagnostic>,
    diagnostics: RawBatch<RawDiagnostic>,
    value_words: RawBatch<u64>,
    constants: RawBatch<RawConstant>,
    type_ranges: RawBatch<RawTypeRange>,
    type_members: RawBatch<RawTypeMember>,
    types: RawBatch<RawType>,
    parameters: RawBatch<RawParameter>,
    instances: RawBatch<RawInstance>,
    semantic_edges: RawBatch<RawSemanticEdge>,
    semantic_nodes: RawBatch<RawSemanticNode>,
    udp_rows: RawBatch<RawUdpRow>,
    udp_tables: RawBatch<RawUdpTable>,
    lexical_tokens: RawBatch<RawLexicalToken>,
    source_libraries: RawBatch<RawSourceLibrary>,
    line_directives: RawBatch<RawLineDirective>,
    edition_findings: RawBatch<RawEditionFinding>,
    protected_envelopes: RawBatch<RawProtectedEnvelope>,
    fsm_pragmas: RawBatch<RawFsmPragma>,
    attributes: RawBatch<RawAttribute>,
    lexical_targets: RawBatch<RawLexicalTarget>,
    macro_definitions: RawBatch<RawMacroDefinition>,
    macro_references: RawBatch<RawMacroReference>,
    includes: RawBatch<RawInclude>,
    declaration_extents: RawBatch<RawDeclarationExtent>,
    end: unsafe extern "C" fn(*mut std::ffi::c_void) -> u32,
}

#[repr(C)]
struct RawErrorView {
    status: u32,
    reserved: u32,
    message: RawString,
}

enum RawError {}

// SAFETY: declarations mirror `src/wrapper/slang_c_api.h`; inputs and the
// sink remain valid for each blocking call, the returned error owner is
// destroyed by the matching shim function, and borrowed views are copied
// before their owner is destroyed.
//
// `-bundle` leaves the archives out of this rlib: the final link reads the
// files build.rs installed (its `rustc-link-search`). Release builds fill them
// with LTO IR (GCC GIMPLE, LLVM bitcode, MSVC `/GL` objects); a bundled copy
// would carry rustc's own archive symbol index, which cannot list GIMPLE or
// `/GL` members, so GNU ld and link.exe would not pull them. The static musl
// C++ runtime that build.rs adds is unbundled too, so that it follows these
// archives on the link line (`native_lto::static_cxx_runtime_link_libs`).
#[link(name = "llg_slang_wrapper", kind = "static", modifiers = "-bundle")]
#[link(name = "svlang", kind = "static", modifiers = "-bundle")]
#[link(name = "fmt", kind = "static", modifiers = "-bundle")]
unsafe extern "C" {
    fn llg_slang_compile(
        request: *const RawCompileRequest,
        sink: *const RawSink,
        out_error: *mut *mut RawError,
    ) -> u32;
    fn llg_slang_parse_metadata(
        request: *const RawMetadataRequest,
        sink: *const RawMetadataSink,
        out_error: *mut *mut RawError,
    ) -> u32;
    fn llg_slang_error_view(error: *const RawError, out_view: *mut RawErrorView) -> u32;
    fn llg_slang_error_destroy(error: *mut RawError);
}

struct ErrorOwner(*mut RawError);

impl Drop for ErrorOwner {
    fn drop(&mut self) {
        // SAFETY: this pointer is null or the unique owner returned by the shim.
        unsafe { llg_slang_error_destroy(self.0) };
    }
}

/// Compile admitted in-memory sources and receive the native capture stream
/// into an owned [`Snapshot`].
pub fn compile(request: &CompileRequest<'_>) -> Result<Snapshot, SlangError> {
    validate_request(request)?;
    let mut builder = StreamBuilder::new(request.options.limits);
    builder.cancel = request.options.cancel.clone();
    let sink = sink_for(&mut builder);
    // The sink's context is `builder`, which is not otherwise used until the
    // blocking call returns.
    let (status, error) = call_native(request, &sink);
    // A receiver's own error explains a sink abort better than the bridge's
    // generic message.
    if let Some(stream_error) = builder.take_error() {
        return Err(stream_error);
    }
    if status != STATUS_OK {
        return Err(take_native_error(status, error));
    }
    if !error.0.is_null() {
        return Err(invalid_native(
            "successful compile returned an unexpected error owner",
        ));
    }
    let (mut decoded, _stream_stage) = builder.finish()?;
    if decoded.edition != request.options.edition {
        return Err(invalid_native(
            "native snapshot language edition does not match the compile request",
        ));
    }
    decoded.default_time_scale = request.options.default_time_scale;
    for file in &mut decoded.files {
        let source_text = request
            .sources
            .iter()
            .find(|source| source.name == file.name)
            .map(|source| source.text)
            .or_else(|| {
                request
                    .library_sources
                    .iter()
                    .find(|source| source.name == file.name)
                    .map(|source| source.text)
            })
            .ok_or_else(|| invalid_native("snapshot file was not an admitted source"))?;
        if source_text.len() as u64 != file.byte_len {
            return Err(invalid_native(
                "snapshot file length does not match admitted source",
            ));
        }
        file.text = source_text.to_owned();
    }
    Ok(decoded)
}

/// Run one blocking native compile of a validated `request`, delivering the
/// capture to `sink`. The caller keeps the sink's context exclusively
/// reserved for the call.
fn call_native(request: &CompileRequest<'_>, sink: &RawSink) -> (u32, ErrorOwner) {
    let raw_sources: Vec<_> = request
        .sources
        .iter()
        .map(|source| RawSource {
            name: raw_string(source.name),
            text: raw_text(source.text, source.raw),
            macro_file_name: source
                .macro_file_name
                .map_or(empty_raw_string(), raw_string),
            flags: u32::from(source.is_compilation_unit) | (u32::from(source.is_library_map) << 1),
            reserved: 0,
        })
        .collect();
    let raw_library_sources: Vec<_> = request
        .library_sources
        .iter()
        .map(|source| RawLibrarySource {
            name: raw_string(source.name),
            text: raw_text(source.text, source.raw),
            library: raw_string(source.library),
            macro_file_name: source
                .macro_file_name
                .map_or(empty_raw_string(), raw_string),
            flags: u32::from(source.is_library_map),
            reserved: 0,
        })
        .collect();
    let raw_library_include_dirs: Vec<_> = request
        .options
        .library_include_dirs
        .iter()
        .map(|dir| RawLibraryIncludeDir {
            library: raw_string(&dir.library),
            path: raw_string(&dir.path),
        })
        .collect();
    let raw_defines: Vec<_> = request
        .options
        .defines
        .iter()
        .map(|define| RawDefine {
            name: raw_string(&define.name),
            value: define
                .value
                .as_deref()
                .map_or(empty_raw_string(), raw_string),
            has_value: u32::from(define.value.is_some()),
            reserved: 0,
        })
        .collect();
    let raw_tops: Vec<_> = request
        .options
        .top_modules
        .iter()
        .map(|name| raw_string(name))
        .collect();
    let raw_include_dirs: Vec<_> = request
        .options
        .include_dirs
        .iter()
        .map(|path| raw_string(path))
        .collect();
    let raw_parameter_overrides: Vec<_> = request
        .options
        .parameter_overrides
        .iter()
        .map(|parameter| RawDefine {
            name: raw_string(&parameter.name),
            value: raw_string(&parameter.value),
            has_value: 1,
            reserved: 0,
        })
        .collect();
    let raw_system_subroutines: Vec<_> = request
        .options
        .system_subroutines
        .iter()
        .map(|prototype| raw_string(prototype))
        .collect();
    let raw_library_order: Vec<_> = request
        .options
        .library_order
        .iter()
        .map(|name| raw_string(name))
        .collect();
    let raw_default_library = request
        .options
        .default_library
        .as_deref()
        .map_or_else(empty_raw_string, raw_string);
    let limits = request.options.limits;
    let raw_request = RawCompileRequest {
        abi_version: ABI_VERSION,
        flags: (if request.options.library_units {
            COMPILE_LIBRARY_UNITS
        } else {
            0
        }) | (if request.options.editor {
            COMPILE_EDITOR
        } else {
            0
        }) | request.options.edition.compile_flag()
            | request.options.compilation_unit_mode.compile_flag()
            | request.options.delay_selection.compile_flag(),
        sources: raw_sources.as_ptr(),
        source_count: raw_sources.len() as u64,
        defines: raw_defines.as_ptr(),
        define_count: raw_defines.len() as u64,
        top_modules: raw_tops.as_ptr(),
        top_module_count: raw_tops.len() as u64,
        include_dirs: raw_include_dirs.as_ptr(),
        include_dir_count: raw_include_dirs.len() as u64,
        parameter_overrides: raw_parameter_overrides.as_ptr(),
        parameter_override_count: raw_parameter_overrides.len() as u64,
        system_subroutines: raw_system_subroutines.as_ptr(),
        system_subroutine_count: raw_system_subroutines.len() as u64,
        library_sources: raw_library_sources.as_ptr(),
        library_source_count: raw_library_sources.len() as u64,
        library_include_dirs: raw_library_include_dirs.as_ptr(),
        library_include_dir_count: raw_library_include_dirs.len() as u64,
        library_order: raw_library_order.as_ptr(),
        library_order_count: raw_library_order.len() as u64,
        default_library: raw_default_library,
        default_library_present: u32::from(request.options.default_library.is_some()),
        max_nesting_depth: crate::stack::MAX_NESTING_DEPTH,
        limits: RawLimits {
            max_sources: limits.max_sources,
            max_source_bytes: limits.max_source_bytes,
            max_diagnostics: limits.max_diagnostics,
            max_instances: limits.max_instances,
            max_parameters: limits.max_parameters,
            max_types: limits.max_types,
            max_value_bits: limits.max_value_bits,
            max_related_diagnostics: limits.max_related_diagnostics,
            max_output_bytes: limits.max_output_bytes,
            max_semantic_nodes: limits.max_semantic_nodes,
            max_semantic_edges: limits.max_semantic_edges,
            max_lexical_tokens: limits.max_lexical_tokens,
            max_type_ranges: limits.max_type_ranges,
            max_type_members: limits.max_type_members,
            max_constants: limits.max_constants,
        },
        default_time_scale: request
            .options
            .default_time_scale
            .unwrap_or(SemanticTimeScale::DEFAULT)
            .raw(),
        cancelled: request
            .options
            .cancel
            .can_cancel()
            .then_some(compile_cancelled),
        cancel_context: ptr::from_ref(&request.options.cancel).cast(),
    };

    let mut error = ptr::null_mut();
    // SAFETY: all request pointers refer to live vectors, borrowed strings or
    // the borrowed cancel token, which remain valid for this blocking call;
    // the sink's callbacks and the cancellation callback match the header's
    // signatures, and the sink's context is reserved by the caller; the error
    // output pointer is writable.
    let status = unsafe { llg_slang_compile(&raw_request, sink, &mut error) };
    (status, ErrorOwner(error))
}

/// The cancellation callback of a [`RawCompileRequest`].
///
/// # Safety
/// `token` is the live [`CancelToken`] of the request.
unsafe extern "C" fn compile_cancelled(token: *const c_void) -> u32 {
    // SAFETY: the caller passes the request's token, which the compile borrows.
    u32::from(unsafe { &*token.cast::<CancelToken>() }.is_cancelled())
}

fn validate_request(request: &CompileRequest<'_>) -> Result<(), SlangError> {
    let limits = request.options.limits;
    if request.sources.is_empty() {
        return Err(invalid_argument("at least one source is required"));
    }
    let total_sources = request
        .sources
        .len()
        .checked_add(request.library_sources.len())
        .ok_or_else(|| limit_exceeded("source count overflowed"))?;
    if total_sources > MAX_SOURCES {
        return Err(limit_exceeded("source count exceeds the native limit"));
    }
    if total_sources as u64 > limits.max_sources {
        return Err(limit_exceeded("source count exceeds max_sources"));
    }
    let mut total = 0_u64;
    let mut names = HashSet::with_capacity(total_sources);
    for source in request.sources {
        validate_name(source.name, "source name")?;
        if source.is_library_map && !source.is_compilation_unit {
            return Err(invalid_argument(
                "library map sources must be compilation units",
            ));
        }
        if !names.insert(source.name) {
            return Err(invalid_argument("source names must be unique"));
        }
        total = total
            .checked_add(source.name.len() as u64)
            .ok_or_else(|| limit_exceeded("source byte count overflowed"))?
            .checked_add(source.text.len() as u64)
            .ok_or_else(|| limit_exceeded("source byte count overflowed"))?;
        if total > limits.max_source_bytes {
            return Err(limit_exceeded("source bytes exceed max_source_bytes"));
        }
    }
    for source in request.library_sources {
        validate_name(source.name, "library source name")?;
        validate_name(source.library, "library name")?;
        if !names.insert(source.name) {
            return Err(invalid_argument("source names must be unique"));
        }
        total = total
            .checked_add(source.name.len() as u64)
            .ok_or_else(|| limit_exceeded("source byte count overflowed"))?
            .checked_add(source.text.len() as u64)
            .ok_or_else(|| limit_exceeded("source byte count overflowed"))?
            .checked_add(source.library.len() as u64)
            .ok_or_else(|| limit_exceeded("source byte count overflowed"))?;
        if total > limits.max_source_bytes {
            return Err(limit_exceeded("source bytes exceed max_source_bytes"));
        }
    }
    if request.options.defines.len() > MAX_DEFINES {
        return Err(limit_exceeded("define count exceeds the native limit"));
    }
    if request.options.top_modules.len() > MAX_TOP_MODULES {
        return Err(limit_exceeded("top module count exceeds the native limit"));
    }
    if request.options.include_dirs.len() > MAX_INCLUDE_DIRS {
        return Err(limit_exceeded(
            "include directory count exceeds the native limit",
        ));
    }
    if request.options.library_include_dirs.len() > MAX_INCLUDE_DIRS {
        return Err(limit_exceeded(
            "library include directory count exceeds the native limit",
        ));
    }
    if request.options.parameter_overrides.len() > MAX_PARAMETER_OVERRIDES {
        return Err(limit_exceeded(
            "parameter override count exceeds the native limit",
        ));
    }
    if request.options.system_subroutines.len() > MAX_SYSTEM_SUBROUTINES {
        return Err(limit_exceeded(
            "system subroutine count exceeds the native limit",
        ));
    }
    if request.options.library_order.len() > MAX_SOURCES {
        return Err(limit_exceeded("library order exceeds the native limit"));
    }
    let mut config_bytes = 0_u64;
    for define in &request.options.defines {
        validate_name(&define.name, "define name")?;
        if define
            .value
            .as_deref()
            .is_some_and(|value| value.contains('\0'))
        {
            return Err(invalid_argument("define value contains a NUL byte"));
        }
        add_input_bytes(&mut config_bytes, define.name.len(), "configuration")?;
        if let Some(value) = &define.value {
            add_input_bytes(&mut config_bytes, value.len(), "configuration")?;
        }
    }
    for top in &request.options.top_modules {
        validate_name(top, "top module name")?;
        add_input_bytes(&mut config_bytes, top.len(), "configuration")?;
    }
    for path in &request.options.include_dirs {
        if path.contains('\0') {
            return Err(invalid_argument("include directory contains a NUL byte"));
        }
        add_input_bytes(&mut config_bytes, path.len(), "configuration")?;
    }
    for dir in &request.options.library_include_dirs {
        validate_name(&dir.library, "library include directory library")?;
        if dir.path.is_empty() || dir.path.contains('\0') {
            return Err(invalid_argument(
                "library include directory path is empty or contains a NUL byte",
            ));
        }
        add_input_bytes(&mut config_bytes, dir.library.len(), "configuration")?;
        add_input_bytes(&mut config_bytes, dir.path.len(), "configuration")?;
    }
    for parameter in &request.options.parameter_overrides {
        validate_name(&parameter.name, "parameter override name")?;
        if parameter.value.contains('\0') {
            return Err(invalid_argument(
                "parameter override value contains a NUL byte",
            ));
        }
        add_input_bytes(&mut config_bytes, parameter.name.len(), "configuration")?;
        add_input_bytes(&mut config_bytes, parameter.value.len(), "configuration")?;
    }
    for prototype in &request.options.system_subroutines {
        if prototype.is_empty() || prototype.contains('\0') {
            return Err(invalid_argument(
                "system subroutine prototypes must be nonempty and contain no NUL bytes",
            ));
        }
        add_input_bytes(&mut config_bytes, prototype.len(), "configuration")?;
    }
    for library in &request.options.library_order {
        validate_name(library, "library name")?;
        add_input_bytes(&mut config_bytes, library.len(), "configuration")?;
    }
    if let Some(library) = &request.options.default_library {
        validate_name(library, "default library name")?;
        add_input_bytes(&mut config_bytes, library.len(), "configuration")?;
    }
    if !request
        .sources
        .iter()
        .any(|source| source.is_compilation_unit)
    {
        return Err(invalid_argument(
            "at least one compilation unit source is required",
        ));
    }
    if [
        limits.max_sources,
        limits.max_source_bytes,
        limits.max_diagnostics,
        limits.max_instances,
        limits.max_parameters,
        limits.max_types,
        limits.max_value_bits,
        limits.max_related_diagnostics,
        limits.max_output_bytes,
        limits.max_semantic_nodes,
        limits.max_semantic_edges,
        limits.max_lexical_tokens,
        limits.max_type_ranges,
        limits.max_type_members,
        limits.max_constants,
    ]
    .contains(&0)
    {
        return Err(invalid_argument("Slang capture limits must be positive"));
    }
    if limits.max_semantic_edges > NATIVE_MAX_RECORDS {
        return Err(limit_exceeded(format!(
            "max_semantic_edges exceeds the native hard ceiling ({NATIVE_MAX_RECORDS})"
        )));
    }
    Ok(())
}

fn add_input_bytes(total: &mut u64, amount: usize, label: &str) -> Result<(), SlangError> {
    *total = total
        .checked_add(amount as u64)
        .ok_or_else(|| limit_exceeded(format!("{label} byte count overflowed")))?;
    if *total > MAX_CONFIG_BYTES {
        return Err(limit_exceeded(format!(
            "{label} bytes exceed the native limit"
        )));
    }
    Ok(())
}

fn validate_name(value: &str, label: &str) -> Result<(), SlangError> {
    if value.is_empty() {
        return Err(invalid_argument(format!("{label} must not be empty")));
    }
    if value.contains('\0') {
        return Err(invalid_argument(format!("{label} contains a NUL byte")));
    }
    Ok(())
}

fn raw_string(value: &str) -> RawString {
    RawString {
        data: value.as_ptr(),
        len: value.len() as u64,
    }
}

/// The bytes a source hands the frontend: `raw` when the file is not UTF-8.
fn raw_text(text: &str, raw: Option<&[u8]>) -> RawString {
    let bytes = raw.unwrap_or(text.as_bytes());
    RawString {
        data: bytes.as_ptr(),
        len: bytes.len() as u64,
    }
}

fn empty_raw_string() -> RawString {
    RawString {
        data: ptr::null(),
        len: 0,
    }
}

fn decode_range(raw: RawRange, files: &[File]) -> Result<Option<SourceRange>, SlangError> {
    if raw.file_id == INVALID_ID {
        if raw.start != 0 || raw.end != 0 {
            return Err(invalid_native("unknown source range has nonzero offsets"));
        }
        return Ok(None);
    }
    let file = files
        .iter()
        .find(|file| file.id == raw.file_id)
        .ok_or_else(|| invalid_native("source range refers to an unknown file"))?;
    if raw.start > raw.end || raw.end > file.byte_len {
        return Err(invalid_native("source range lies outside its file"));
    }
    Ok(Some(SourceRange {
        file_id: raw.file_id,
        start: raw.start,
        end: raw.end,
    }))
}

fn enforce_count(actual: u64, limit: u64, label: &str) -> Result<(), SlangError> {
    if actual > limit {
        Err(invalid_native(format!(
            "native {label} exceed the configured limit"
        )))
    } else {
        Ok(())
    }
}

fn checked_window(
    start: u64,
    count: u64,
    len: usize,
    label: &str,
) -> Result<std::ops::Range<usize>, SlangError> {
    let start = usize::try_from(start)
        .map_err(|_| invalid_native(format!("{label} start does not fit usize")))?;
    let count = usize::try_from(count)
        .map_err(|_| invalid_native(format!("{label} count does not fit usize")))?;
    let end = start
        .checked_add(count)
        .ok_or_else(|| invalid_native(format!("{label} range overflowed")))?;
    if end > len {
        return Err(invalid_native(format!("{label} range is out of bounds")));
    }
    Ok(start..end)
}

/// Borrow one foreign array after validating its pointer and representable size.
///
/// # Safety
/// For nonzero `len`, `data` must reference `len` aligned initialized values
/// owned by the live native snapshot and remain valid for the returned borrow.
unsafe fn foreign_slice<'a, T>(
    data: *const T,
    len: u64,
    label: &str,
) -> Result<&'a [T], SlangError> {
    if len == 0 {
        return Ok(&[]);
    }
    if data.is_null() {
        return Err(invalid_native(format!(
            "nonempty {label} has a null pointer"
        )));
    }
    if data.align_offset(std::mem::align_of::<T>()) != 0 {
        return Err(invalid_native(format!(
            "nonempty {label} has a misaligned pointer"
        )));
    }
    let len = usize::try_from(len)
        .map_err(|_| invalid_native(format!("{label} length does not fit usize")))?;
    if len > isize::MAX as usize / std::mem::size_of::<T>() {
        return Err(invalid_native(format!(
            "{label} byte length exceeds isize::MAX"
        )));
    }
    // SAFETY: the caller provides the alignment, initialization, ownership,
    // and lifetime guarantees documented above; length arithmetic was checked.
    Ok(unsafe { slice::from_raw_parts(data, len) })
}

/// Copy and validate one UTF-8 string borrowed from the native snapshot.
///
/// # Safety
/// For nonzero length, `raw.data` must reference that many initialized bytes
/// owned by the live snapshot.
unsafe fn copy_string(raw: RawString, label: &str) -> Result<String, SlangError> {
    // SAFETY: the caller establishes the snapshot lifetime and byte validity;
    // foreign_slice validates null and representable length.
    let bytes = unsafe { foreign_slice(raw.data, raw.len, label)? };
    str::from_utf8(bytes)
        .map(str::to_owned)
        .map_err(|_| invalid_native(format!("{label} is not valid UTF-8")))
}

/// Copy arbitrary bytes borrowed from the native snapshot.
///
/// # Safety
/// For nonzero length, `raw.data` must reference that many initialized bytes
/// owned by the live snapshot.
unsafe fn copy_bytes(raw: RawString, label: &str) -> Result<Vec<u8>, SlangError> {
    // SAFETY: the caller establishes the snapshot lifetime and byte validity;
    // foreign_slice validates null and representable length.
    Ok(unsafe { foreign_slice(raw.data, raw.len, label)? }.to_vec())
}

fn charge_output_string(total: &mut u64, raw: RawString, limit: u64) -> Result<(), SlangError> {
    *total = total
        .checked_add(raw.len)
        .ok_or_else(|| invalid_native("native output string byte count overflowed"))?;
    if *total > limit {
        return Err(invalid_native(
            "native output strings exceed the configured max_output_bytes",
        ));
    }
    Ok(())
}

fn take_native_error(status: u32, owner: ErrorOwner) -> SlangError {
    let kind = status_kind(status);
    if owner.0.is_null() {
        return SlangError::new(kind, format!("Slang failed with status {status}"));
    }
    let mut view = RawErrorView {
        status: 0,
        reserved: 0,
        message: empty_raw_string(),
    };
    // SAFETY: owner contains a live error and `view` is writable.
    let view_status = unsafe { llg_slang_error_view(owner.0, &mut view) };
    if view_status != STATUS_OK {
        return SlangError::new(kind, format!("Slang failed with status {status}"));
    }
    if view.status != status {
        return invalid_native("native error status does not match the call status");
    }
    if view.reserved != 0 {
        return invalid_native("native error reserved field is nonzero");
    }
    // SAFETY: the message borrows from `owner`, which remains live through copy.
    let message = unsafe { copy_string(view.message, "native error message") }
        .unwrap_or_else(|_| format!("Slang failed with status {status}"));
    SlangError::new(kind, message)
}

fn status_kind(status: u32) -> SlangErrorKind {
    match status {
        STATUS_CANCELLED => SlangErrorKind::Cancelled,
        STATUS_INVALID_ARGUMENT => SlangErrorKind::InvalidArgument,
        STATUS_LIMIT_EXCEEDED => SlangErrorKind::LimitExceeded,
        STATUS_FRONTEND_ERROR => SlangErrorKind::Frontend,
        STATUS_INTERNAL_ERROR | STATUS_SINK_ABORTED => SlangErrorKind::Internal,
        _ => SlangErrorKind::InvalidNativeData,
    }
}

fn invalid_argument(message: impl Into<String>) -> SlangError {
    SlangError::new(SlangErrorKind::InvalidArgument, message)
}

fn cancelled(cancelled: Cancelled) -> SlangError {
    SlangError::new(SlangErrorKind::Cancelled, cancelled.to_string())
}

fn limit_exceeded(message: impl Into<String>) -> SlangError {
    SlangError::new(SlangErrorKind::LimitExceeded, message)
}

fn invalid_native(message: impl Into<String>) -> SlangError {
    SlangError::new(SlangErrorKind::InvalidNativeData, message)
}

#[cfg(test)]
mod tests;
