# Slang C wrapper

The C++ wrapper compiles admitted source buffers and streams the captured flat
tables through the C ABI (`LLG_SLANG_ABI_VERSION`) into a caller-supplied sink (`LlgSlangSink`). Capture
finishes while Slang's compilation is live; the compilation is then destroyed
and each table is delivered in bounded batches and released as soon as it has
been delivered (semantic nodes chunk by chunk). C++ lifetime management stays
behind the boundary; nothing native outlives `llg_slang_compile`.

Snapshot strings are interned in stable native storage. Export charging still
counts every string view, so admission limits retain their logical byte contract.
Pending edge storage is released as each ordered final window is copied.

Capture preserves typed declarations, values, dimensions, source/lexical data,
instance topology, references, diagnostics and ordered expression edges. Library-unit
recovery supplies bounded declaration/navigation data without claiming executable
completeness. Named connections retain separate child-port labels and parent-scope
actuals; an implicit `.name` connection's single token keeps the label role in
every capture mode; array instances retain HDL indices. Pattern operands preserve position
and declaration order even when expression IDs repeat.
Class constraint blocks and their constraint trees are captured as semantic
kinds 29/30 with ordered roles; `randomize` calls carry a class/scope tag and
a BODY edge to their inline constraints. `dist` expressions keep their items and
`:=`/`:/` weights as ordered roles; foreach constraints name their loop variables.
Loop-generate entries retain their parent array's external name and their
elaborated source index for owned hierarchical paths.
Protected envelopes (`pragma protect begin_protected`/`begin`, and the
Verilog-XL `` `protected``/`` `protect`` directives, lexed with Slang's legacy
protect option) are captured from the directive trivia as one record per
opening directive, with the enclosing module/interface/program/package name;
Slang itself skips the encoded blocks and cannot decrypt
([consumers](../../docs/config.md#lsp-protected-source)).
FSM recognition pragma comments (IEEE 1800-2009 40.4: block or one-line
comments whose text starts with `tool`) are taken from the leading trivia of
every source token, positioned by walking back from the token, with the
enclosing module/interface/program name and, for a comment directly before
the first declarator of a data, net, port or parameter declaration, every
declarator of that declaration. Only designs with such comments pay for the
instance walk that lists each declaration's elaborated instances.

Native source access is cache-only. Ordered library include prefixes attach to
their named `SourceLibrary` and cannot authorize a native filesystem read.
Flagged library-map buffers use Slang's map parser and preprocessor; its
configuration syntax nodes enter the same compilation as ordinary sources.
See [safe FFI](../ffi/readme.md),
[owned DB](../core/db/readme.md), [source layout](../../docs/source_layout.md)
and [patch preparation](../../patches/README.md).

## Native budgets

Defaults and structural ceilings: the `kHardMax*` and default-limit comments in
`slang_c_api.cpp`. A larger export budget does not bound total Slang/Rust RSS.

## Cancellation

A request may name a callback (`LlgSlangCompileRequest::cancelled`). The compile
asks it at every buffer the preprocessor enters or leaves and after every syntax
tree, through Slang's `Compilation::checkpoint` at every instance, generate block,
class, subroutine and procedure of the elaboration and analysis visits (the
`slang-operator-overload` and `slang-block-parameter-defparam` patches), at every
MiB of exported bytes during the capture, and at intervals of the loops that
export nothing. A cancelled compile throws out of Slang, destroys everything it
built, returns its heap pages to the system and ends with
`LLG_SLANG_STATUS_CANCELLED`. Without a callback each of these places costs one
predicted branch, or none in the capture, whose byte charge is one comparison in
both cases. The stream asks no callback: its receiver aborts it.

## Library sources and recovery

- Library sources follow the compilation-unit mode: one syntax tree per file in
  separate mode, one per library in merged mode. Each instance's, package's and
  compilation unit's source library is exported in `source_libraries` (at most
  one record per node), never inferred from file names.
- Diagnostics go through `DiagnosticEngine` mappings; `ReportedDiagnostic`
  records are copied synchronously, keeping intrinsic errors despite suppression
  and effective error severities. Capture adds two located errors of its own:
  a structure pattern naming a member twice (`PatternStructDuplicateMember`,
  decision S12-D2) keeps only the first entry, so the owned import stays valid;
  an untyped assignment pattern as a `default` value (`PatternUntypedDefault`,
  IEEE 1800-2009 10.8) keeps the frontend's per-leaf elements for the same
  reason.
- Library-unit recovery visits each module/generate body once, including
  referenced definitions and scopes, and captures declaration topology, direct
  references and named connections with exact type-dimension bindings.
  Temporary instances attach to definition-parent scopes; ports and parameters
  use scoped Slang lookup. Initializer/continuous-assignment syntax is recovered
  when error types lose operands, never across unrelated scopes. Actuals bind in
  the enclosing module/generate scope even when isolated analysis lacks the
  child; labels bind to child ports. Recovery is navigation-only under unchanged
  limits.
- Slang elaborates one module, interface or program definition per name and
  warns on another one with the same name (`DuplicateDefinition`). Full
  capture adds each same-named definition body that no instance reached as
  an uninstantiated instance (nameless, never a top, like Slang's own
  unreferenced definitions) after the diagnostics are taken, so its names
  bind within that body and it adds no diagnostics
  (`captureShadowedDefinitions`). Instantiations inside any uninstantiated
  body stay Slang placeholders, whose labels full capture leaves unbound.
- Type records are canonical. The typedef a declared type names is exported
  separately: an `LLG_SLANG_EDGE_TYPEDEF` edge from each value declaration,
  typedef and explicit cast to the typedef declaration (index: dimensions
  declared above it), the
  `typedef_id`/`typedef_depth` of each aggregate member and of the one
  unnamed member of an enum type (its base type), and the
  `LLG_SLANG_TYPEDEF_BUILTIN` auxiliary bit of a typedef renaming a built-in
  type.
- Editor capture (`LLG_SLANG_COMPILE_EDITOR`, the language server's
  captures) omits the facts only simulation reads and records what only tokens
  and navigation need; the flag's comment in `slang_c_api.h` lists both. Every
  other node and edge is the same; definitions that only a shadowed definition
  instantiates are added. A simulator capture does nothing of the latter but
  test the flag: what a function that every capture calls does for the editor
  is behind the test, in a `LLG_NOINLINE` function so the code around it stays
  the same.
  The transparent members it omits were a tenth of the nodes of a class library.
- The added names are lexical data. A name that would need a semantic node of
  its own (one in a generic class that nothing specializes, or written in a
  macro argument or class header) is bound to the text of its declaration
  instead (`bindByText`, `LlgSlangLexicalTarget::target_token`). A name that
  Slang evaluates and discards is looked up again in the scope of the symbol
  or statement block being visited (`lookupContext`, `captureNames`), and one
  in an expression that failed to bind where Slang keeps no operand
  (`bindInvalidNames`). A hierarchical name through an instance that is not
  elaborated is walked through the captured definition bodies after the
  traversal (`bindUnelaboratedName`).
- A full capture that exhausts its semantic-node budget walks the elaborated
  design once more to report about how many nodes it needs
  (`SemanticNodeCount`); within 4% on UVM 1.2 and the perf designs.
- Simulation capture exports which package items name references reached
  through each import declaration (IEEE 1800-2009 37.12 detail 4): after the
  root traversal, when every lookup has run, `captureImports` reads Slang's
  recorded lookup results (the reference map for an explicit import, the
  scope's wildcard import data for a wildcard one) and emits one
  `LLG_SLANG_EDGE_IMPORTED` edge per item, in declaration order, from the
  import declaration node. An item reached through a package's re-export
  (26.6) also marks the import the exporting package declares. The cost is
  one pass over the import declarations.
- Full capture names the path of a member access or method call
  through a virtual interface (IEEE 1800-2009 25.9) whose member or callee
  is, or lies in, an interface instance nested in the handle's interface, or
  lies in a generate block there (`v.tx`, `v.a.l.x`, `v.tx.f()`, `v.g.x`):
  Slang keeps only the handle and the member, so
  `captureVirtualInterfaceScopes` walks the member's parent scopes up to the
  handle type's interface instance and emits one
  `LLG_SLANG_EDGE_VIRTUAL_INTERFACE_SCOPE` edge per scope, outermost first,
  each target named as written (an instance array element with its indices).
  A member of the interface itself or a clockvar (`v.x`, `v.cb.x`) gets none.
- Simulation capture links each class definition (and generic class
  definition) to its forward typedefs (`typedef class c;` or `typedef c;`,
  IEEE 1800-2009 6.18, 8.25), which are scope members of their own: after the
  root traversal, `captureForwardDeclarations` emits one
  `LLG_SLANG_EDGE_FORWARD_DECLARATION` edge per typedef that has a node, in
  the declaration order Slang chains them, so the links create no node and
  keep the traversal's numbering; specializations carry none.
- An instance array node stores its declared range in `auxiliary` (left in
  bits 0-31, right in bits 32-63); the instances it holds keep their indexed
  names.
- A block statement stores the byte offset + 1 of its `begin`/`fork` keyword
  in `auxiliary`, and a task or function body list the offset + 1 of the
  token after the subroutine name, so `core::db` reports VPI statement lines
  without reading syntax.
- Typedef-name and type-parameter lexical kinds come from Slang's resolved
  symbol kind (`TypeAlias`, `TypeParameter`); value parameters keep the
  parameter kind. Cast
  targets and `$bits`/`type()` operands bind to the alias their expression type
  resolved, only when the spelling matches.
- Both capture modes bind, from the resolved AST, the name tokens no reference
  node carries: `::` qualifiers to the enclosing package or class, the package
  and member names of import and export items (references, never
  declarations), hierarchical path steps to the symbols of Slang's resolved
  path, `disable` targets and symbol operands, called subroutine names, and
  interface-port type names.
  System subroutine and built-in method names get the
  `LLG_SLANG_LEXICAL_SYSTEM_SUBROUTINE` kind with no target: every written
  `$name` token from its spelling (also where no expression is captured, or
  Slang cannot resolve it), keyword-spelled array methods (`unique`, `and`,
  `or`, `xor`), and methods Slang builds without syntax (std `process`,
  `semaphore`, `mailbox` and the implicit class `srandom`, `get_randstate`,
  `set_randstate`). The `std` of `std::randomize` gets the package kind with
  no target. Slang wraps a
  failed statement or expression, with its enclosing list, in an Invalid node
  the AST visitor never enters; capture walks that child for lexical bindings
  only (no semantic nodes), so only the names Slang could not resolve stay
  unbound identifiers. The width of a size cast (`(W-1)'(x)`, IEEE 1800-2009
  6.24.1) is evaluated and discarded by Slang, so capture looks its names up
  again in the scope of the symbol or statement block being visited and binds
  them as references (`bindSizeCastNames`). Slang never binds the actual of a
  named connection to a port the definition lacks (PortDoesNotExist) or of a
  repeated one (DuplicatePortConnection); capture binds it in the instance's
  connection context after the diagnostics are taken and walks it the same
  way, lexical bindings only (`bindUnboundConnectionNames`).
- Named statement blocks, labeled statements (Slang makes each one a named
  block) and generate block names get `LLG_SLANG_LEXICAL_BLOCK` from the
  syntax, so declaration-only capture classifies them too: the opening name is
  the declaration, a matching end label (`end : blk`, `join : f`) binds to it
  (the end labels of other declarations bind in editor capture),
  and resolved references (`disable blk`, the `g` of `g[0].x`) take the kind
  from the bound generate or statement-block scope. Instance names keep their
  kind. A keyword carries `LLG_SLANG_LEXICAL_CONTROL_FLOW` only where its
  syntax position makes it control flow: the `default` of a case,
  case-generate, property-case or randsequence-case item, the `unique`,
  `unique0` or `priority` of an if or case statement, the `disable` of a
  disable statement (not of `disable iff`), the keyword of an initial, final
  or always* procedure (not a UDP `initial` or the `always` property
  operator), and the keyword of a continuous assignment, net alias or
  procedural assign, deassign, force or release statement. Struct and union
  members and class properties are `LLG_SLANG_LEXICAL_FIELD`: a member
  declaration nothing references still gets the declaration role from the
  syntax, every member step of a select (`s.a.b`, `pk::v.f`, `u.p.f`) and an
  assignment-pattern member key (`'{a: 1}`) bind to the member (import item
  names: see the bindings above). A `` `define `` name has the declaration
  role without a semantic target. Words that are control flow
  everywhere are left to the consumer's text classification.
- Text macros: a use site keeps its `` `NAME `` directive token and its
  written actual arguments. Expanded tokens carry
  `LLG_SLANG_LEXICAL_MACRO_EXPANSION`. One whose text is written in the
  outermost usage's arguments (its fully original location lies at or after
  the use site in the same buffer and spells the token) also carries
  `LLG_SLANG_LEXICAL_MACRO_ARGUMENT`, takes the written range and replaces the
  written copy, so it keeps its own kind and binding: names bind through
  lexical bindings keyed by that range, because Slang's reference and
  declaration nodes span the use site. Every other expanded token is macro
  body text and spans the use site; its fully original location is the
  `` `define `` body text it was copied from (`Capture::macroBodySpan`), so
  its lexical bindings are keyed by the body range and bind the body token:
  every expansion binds it again, and the merge keeps a kind and role only
  when all bindings agree. In editor capture it has a target record
  (`LlgSlangLexicalTarget`) for each declaration an expansion resolves it to.
  The expansion copy also keeps a binding at its use-site range; it gives
  the copy no kind or role, only the compilation-unit forward-reference
  flag, which is decided where the macro expands.
  The formal arguments of a `` `define `` and the body tokens that spell them
  are `LLG_SLANG_LEXICAL_MACRO_FORMAL`; other body names are identifiers
  until an expansion binds them. The net type of `` `default_nettype ``
  (`none` included) is a keyword.
- In editor capture, attribute names are `LLG_SLANG_LEXICAL_ATTRIBUTE` without a
  target, from the syntax. Slang parses the variables of a clocking item as the same syntax.
- In editor capture, the preprocessor's macro and include events
  (`MacroCapture`) give one
  `LlgSlangMacroDefinition` per effective `` `define ``, one
  `LlgSlangMacroReference` per written name and resolution (with the uses in a
  body resolved where it is expanded), and one `LlgSlangInclude` per resolved
  directive, so consumers scan no source text.
- In editor capture, `LexicalCapture` gives one `LlgSlangDeclarationExtent` per
  module, interface, program, package, class, function or task declaration
  whose text is in one file: its name and its syntax range.
- Class specializations: the names written in a `C#(...)::name` value
  assignment bind from the overridden parameter initializer when this use
  site wrote it, else by lookup in the context of the symbol or statement
  block being visited, the same context as size cast widths (Slang shares a
  specialization between equal assignments).

## Parameter overrides

Overrides are planned before the elaborating compilation: trees are parsed
first, and a throwaway compilation sharing them instantiates the tops (requested,
or uninstantiated outermost default-library modules/programs) to classify each
target (`slang_c_api.cpp` override planning comments). Type parameters get
`type(VALUE)` through the tracked Slang patch; local parameters are rejected
(`LocalParameterOverride`) and dropped. Classification uses default types, so a
type that depends on another override is not re-derived. Messages show the
given spelling.

## Assignment patterns

Every position keeps an `OPERAND`, even when positions share one expression ID;
structural children may deduplicate shared IDs, indexed operands may not. An
erroneous intermediate default omits its placeholder without discarding valid
bound elements. Unresolved index keys keep `INDEX` expression edges.

## Edge indexes

Role/index and child-target indexes are built only for parents with at least 64
edges. Child attachment keeps target deduplication and the original next-child
index, including gaps after role conversion. There is no per-node index storage,
so many duplicate child positions can still make front removal linear in that
target's duplicates.
