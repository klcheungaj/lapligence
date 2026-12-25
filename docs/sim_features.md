# Simulator Feature Checklist — IEEE 1364 / IEEE 1800

This is the maintained `llg` simulation-feature inventory. Support is limited to
the forms and contexts stated below; it does not imply full IEEE conformance or
synthesis-tool acceptance. Semantic choices where the standard needed
interpretation, with portable test cases, are in the
[LRM decision register](lrm_decisions.md).

<a id="dynamic-value-migration-acceptance-boundary"></a>

<a id="status-markers"></a>

## Status and review basis

**Source review: 2026-09-27, supplied project snapshot.** This inventory follows
frontend admission and the owned elaborated database through semantic checks,
IR/lowering, whole-model C emission and runtime consumers. Regression sources
were inspected alongside those paths. Parser acceptance, an IR variant, a
legacy C-rendering helper or a test name alone does not establish execution
support. Simulator status is not an LSP or synthesis-support guarantee.

Generated models store packed values in the compact descriptor (value ABI 5)
with GMP kernels for wide multiplication, division, modulo and power, built from
the bundled `vendor/gmp` sources. There is no user-facing value selection. The
legacy descriptor (ABI 4) and portable kernels are development references for
parity tests only. See [the facade contract](../src/sim/rt/value/facade.md).

| Marker | Meaning |
| --- | --- |
| 🟦 Source-implemented | A source implementation exists for the explicitly stated scope; not a claim of full family or IEEE conformance. |
| 🟨 Partial | Some forms execute, but context, lifetime, representation or known behavior gaps are identified. |
| ❌ Not implemented / rejected | No supported built-in execution path for the named scope; language-illegal forms are identified separately. |
| 🚫 Unsupported by design | Legal legacy construct that `llg` deliberately does not simulate (user decision 2026-10-08). The run stops before C generation with `error: <file>:<line>:<col>: unsupported: <construct> (<family>) is not supported by llg`; it is never ignored, run as a no-op or reported as a generic failure. The row names the family and the construct. |
| ⬜ Out of scope | Unimplemented advanced forms outside the current scope. |
| ✅ Accepted | Reserved for a specific scope with matching post-change HDL execution evidence, not a whole-family claim. |
| ⚠️ Undefined behavior (Qxx) | Owner-directed provisional disposition for a named interaction whose recorded result lacks a settled conformance oracle under the supplied references. This is not an IEEE designation for the whole feature. |

The current review did **not** rerun the Rust/frontend/public-CLI HDL suites:
a Rust toolchain was unavailable. Coverage-data checks and handwritten native C
component probes were run, including a sanitized value-isolation probe; these do
not qualify generated HDL models. No row is promoted to ✅ by this review.
Historical Linux acceptance is not evidence for subsequent changes or native
Windows/macOS execution. See the [test guide](../tests/readme.md) for test
contracts and the [source/test map](#source-and-regression-evidence) below for
implementation entry points.

The current stackless runtime has no sanitizer-specific stack-switch path; its
configured generated-model lanes use ordinary ASan/UBSan flags. Configuration
alone is not fresh execution evidence or native-platform qualification.

Every rejected form named in [known issues](known_issues.md) is a
compile-time error, located where lowering has a source node, or a run-time
stop with a message id; each section there
gives Status, Symptom, Cause, Intended direction and Reproduce (FIN-001 X1).
`negative_fixture_sweep` fails when a `neg_*`/`reject_*` fixture generates a
C model without a listed run-, link-time or strict-2001 reason, and
[`ki_audit`](../tests/fixtures/sim/feature_completion/ki_audit/readme.md)
pins the limits that had no test.

References: **V** = IEEE 1364-2001; **SV** = IEEE 1800-2009. Revision tags retain
**[1995]**, **[2001]**, **[1364-2005]**, **[SV-2005]** and **[SV-2009]**.

## Coverage summary

<!-- Capability counts: one marker + bold feature heading in sections 1-12.
     Do not count legend entries, paragraphs, test cases or Annex productions. -->
| Section | 🟦 Source | 🟨 Partial | ❌ Missing | 🚫 Unsupported by design | ⬜ Out of scope | ✅ Accepted | Total |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1. Lexical/literals | 4 | 0 | 0 | 0 | 0 | 0 | 4 |
| 2. Data types | 3 | 10 | 0 | 0 | 0 | 0 | 13 |
| 3. Modules/ports/elaboration | 4 | 5 | 0 | 0 | 0 | 0 | 9 |
| 4. Scheduling/processes | 4 | 3 | 0 | 0 | 0 | 1 | 8 |
| 5. Procedural statements | 5 | 7 | 0 | 1 | 0 | 0 | 13 |
| 6. Timing controls | 0 | 7 | 0 | 0 | 0 | 1 | 8 |
| 7. Expressions/operators | 4 | 13 | 0 | 0 | 0 | 0 | 17 |
| 8. Continuous/structural | 5 | 11 | 0 | 1 | 0 | 1 | 18 |
| 9. Functions/tasks | 1 | 5 | 1 | 0 | 0 | 0 | 7 |
| 10. System tasks/functions | 13 | 8 | 1 | 4 | 0 | 0 | 26 |
| 11. Compiler directives | 6 | 1 | 0 | 2 | 0 | 0 | 9 |
| 12. Verification/foreign interfaces | 1 | 18 | 0 | 1 | 0 | 0 | 20 |
| **Total** | **50** | **88** | **2** | **9** | **0** | **3** | **152** |

**141 rows have some source implementation; 88 of those remain partial and
three are accepted.** The accepted rows (`always_ff` and writer rules; combined
and negative timing checks; event controls on string expressions) carry
post-change HDL execution evidence from RTL-013 and RTL-099, from ADV-010 and
from the SIM-014 `string_element_events` fixture; other rows have no
row-level acceptance promotion yet, which does not mean they lack passing tests.

These are **grouped capability rows**, not individual grammar productions or a
language-support percentage. A partial row can contain both substantial working
behavior and unsupported combinations. Macros/includes are counted once in §11;
immediate/deferred assertions, sequential UDPs and major missing verification
families are distinguished rather than hidden in broader rows. Changes in row
count therefore do not imply newly implemented simulator functionality.

The [SYN-038 Annex assignments](../tests/syn038_annex_assignments.json) are a
separate finite-profile inventory: 811 extracted Annex names and 794 reference
names have 665 in common, yielding 940 distinct names. Their dispositions are
228 Core, 61 Extended, 15 implemented simulator forms outside Core, 414 profile
exclusions and 222 aliases/helpers, with zero unassigned names. The
[pairwise source](../tests/syn038_pairwise.json) accounts for 1,849
selected Core cases, 296 impossible cases and 102 cases outside the profile
(2,247 raw cases). A ledger assignment or covered case records its selected
scope and witness; it does not establish all legal contexts or a fresh pass.

<a id="syn-039-selected-profile-completion-boundary"></a>

## Selected-profile acceptance boundary

SYN-038/SYN-039 targets a finite Verilog-2001/SystemVerilog-2009 RTL Core plus
selected Extended forms: fixed values/ports/processes, bounded tagged/pattern
cases, fixed-array methods and memory views, combinational UDPs, library/config
selection and structural bind. The [integrated regression sources](../tests/sim_syn039_acceptance.rs)
compose array-of-record, interface/generate-memory, aliased wired-network and
tagged-pattern/UDP/configuration/bind designs with runtime stimulus in both
optimizer modes. This is not universal IEEE or hardware-synthesis coverage.

The preceding checklist records a historical clean-export acceptance at code
revision `006e874851d05ecda2a0964b6fb097d0933a3fc4`: 3,055 main-suite passes,
five separately run ignored resource tests and 111 targeted generated-model
sanitizer tests on WSL2 Linux x86_64. Those results are retained as historical
provenance, **not re-executed or independently confirmed by this review**. Native
Windows/macOS and other release-matrix hosts remain unqualified here. Current
feature rows must still honor their explicit limits even when a selected-profile
ledger is complete.

The selected packed conditional policy converts Z/Z to X for an ambiguous
condition (§7). The generated fixed-array ceiling is 2^44 cells for integral
arrays and arrays of values stored on use, and 16,777,216 cells for arrays allocated whole ([resource
limits](#resource-limits)), not unlimited language capacity. N12 admits literal/macro-generated
configuration blocks in library maps under the formal grammar despite conflicting
adjacent prose; this remains the owner's 2026-09-27 policy, not a claimed IEEE
correction. Per-library `-incdir` behavior is described in §3. Q01 mixed-state
structure-pattern constants have a member-specific two-state conversion path.
Q02 memory-file intersections are resolved by SIM-027: word extension follows
unsized-literal rules (SV §§21.4, 5.7.1), two-state words read X/Z as 0
(SV §21.4.2), range intersections terminate or warn as SV §21.4 prescribes, and
same-slot readers are tested against the allowed interleavings (V §§5.3–5.4;
SV §§4.3–4.7) in the
[sim_027 conformance fixtures](../tests/fixtures/sim/feature_completion/sim_027/readme.md).
Two Q02 corners stay open and are classified by the results the text allows.
SV §21.4.2 sits under "Reading 2-state types" and does not say whether "out of
range" for an enum means the base width or the member set, so a fitting
non-member word (also an X/Z word of a four-state enum) may be stored or end
the load with an error; llg stores it (S27-D4, industry-standard behaviour).
SV §21.4 and V §17.2.8 list the legal file contents but give no consequence
for a malformed token; llg ends the load there (S27-D5, llg choice). The
[Q02 characterization goldens](../tests/fixtures/sim/undefined_behavior/readme.md)
record only what llg does today and list the allowed results per source; they
are not conformance oracles. Q03 member-NBA retagging is resolved from SV
§§4.9.4, 10.4.2, 7.3.2 and 11.9: a member write whose member is inactive at
commit is a run-time error and stores nothing, and one whose member is active
at commit publishes its issue-time value (§2). Reporting a member NBA issued
under another tag at issue, and dropping it even when its member is active
again at commit, is llg's reading, and continuing after either error is owner
policy (§2). Comparisons with other simulators are corroboration, not a
normative resolution.

The six SYN-034 optional target uses remain outside this selected profile:
elaboration-only static class methods/constant objects; operator overloading;
elaboration-only fixed-input locator results; legacy procedural assign/deassign
(unsupported by design in every form) or static-initialization force; module-body specparams; and finite
assertion/monitor synthesis. Profile exclusion does not negate separately
implemented simulator behavior. PLA tasks are unsupported by design (§10).

## Target language editions

`--edition v2001|sv2009` selects one compilation-wide policy; the default is `sv2009`.
`` `begin_keywords `` / `` `end_keywords `` change lexical keywords in 2009,
not that policy; the 2001 profile rejects them. The pinned Slang API exposes
semantic checks from 2017 onward; the project's 2009 keyword, time and
later-form gates do not establish complete 2009 semantic conformance.

| Boundary | Verilog-2001 | SystemVerilog-2009 |
| --- | --- | --- |
| Legacy modules, ANSI/non-ANSI ports, `assign`, `always @*`, `$display`, `$finish`, `$signed` | Admitted | Admitted |
| Declaration initialization | Active-process race retained | Static initialization precedes ordinary processes, ordered by static reads |
| `logic`, `typedef`, packed structures, type parameters, patterns, `always_comb` | Rejected | Admitted within the feature limits below |
| Whole unpacked-array values, assignments and ports | Rejected; memory declarations, indexed elements and admitted memory-I/O storage arguments remain legal | Admitted fixed forms |
| Unbased-unsized literals and SV-only `for` headers | Rejected | Admitted |
| `$clog2` | Rejected | Admitted |
| Keyword-free later grammar: every parsed syntax kind outside the 1364-2001 Annex A allowlist, plus shape checks on admitted kinds — queue/dynamic/associative and `[size]` dimensions, multiple packed ranges, end and statement labels, `.name` connections, `edge` events, casts, time literals, inline/region-free/unnamed generate loops, `localparam` or keyword-less parameter ports, module lifetimes, declaration qualifiers, named or empty call arguments, nested assignments, `&&&` predicates, non-2001 parameter/net/argument/function result types, direction-less or array arguments, default/output function arguments, input-less functions, multi-statement or empty subroutine bodies, unnamed-block declarations, procedural declaration initializers, empty `()` on user subroutines — including forms built by macros | Rejected with a source-located strict-edition diagnostic (a macro-built form at its use site) | Admitted |
| Variable drivers: continuous assignment, gate output or output/inout port connection driving a variable; variable input/inout port (V §§6.1, 7.1, 12.3.9.2) | Rejected | Admitted |
| Later `$countbits`, `assert final`, `$assertcontrol`, covergroup bins `with`/`matches`/set-expression forms | Rejected | Rejected; later internal paths do not override the selected edition |
| `ref` formal of a static subroutine (SV §13.5.2) | Rejected (`ref` is SV-only) | Rejected as an error, not a frontend warning |

Unknown system names require explicit registration. The selected edition's
standard-name allowlist is an **admission policy, not a built-in implementation
list**: unimplemented standard routines can reach the VPI fallback and fail for
lack of a registration (§10). [Edition regression sources](../tests/sim_edition.rs)
include unbased literals, function/multiple-step `for` headers and memory-storage
exceptions; they were not rerun here. The [RTL-019 suite](../tests/sim_feature_completion/rtl_019.rs)
executes every keyword-free later form under 2009 and rejects each one alone
under 2001, and keeps the legal 2001 neighbours (including `$readmemh`/`$fread`
storage arguments) executing in both editions. The 2001 grammar check is closed:
the wrapper's `Verilog2001SyntaxProfile` walks the parsed, macro-expanded syntax
trees, admits only the syntax kinds that IEEE 1364-2001 Annex A productions
produce and checks their optional parts, so a later form needs no listing to be
rejected. The [RTL-106 suite](../tests/sim_feature_completion/rtl_106.rs)
rejects macro-built and further keyword-free forms and the variable drivers,
checks that each negative compiles under 2009, and executes a legal 2001
composition (UDP, gates, defparam, named generate loops, fork/join, force,
events, macro-built blocks and calls) on every value backend in both editions.
Semantic rules the grammar cannot express (for example an `output real` module port)
remain admitted unless the frontend rejects them; see the
[known issue](known_issues.md#strict-2001-profile-checks-grammar-and-listed-semantics).

`--compilation-units separate|merged` defaults to `separate`. Separate mode gives
each source its own preprocessor and `$unit` scope; merged mode shares them in
caller order while preserving file identities. Library sources follow the same
mode, merged per library rather than with work sources. Included buffers belong to their
including source. Repeated `--include-dir`/`-I` and `--define`/`-D` options are
supported.

Include directories also supply definitions, so passing only the top file is
enough: when the given sources instantiate, import or `::`-reference a module,
interface, program, package, primitive, checker or class that none of them
declares, `llg` scans the `.v`/`.sv` files directly inside each include directory
(not subdirectories), whatever their names, and adds each file that declares a
missing definition as a library unit (it never becomes a top), repeating for
what those files need. A definition declared in more than one such file stops
the compile with an error naming every file; one declared nowhere keeps the
frontend's unknown-module error.

`-G`/`--param-override NAME=VALUE` (and `llg.toml` `compile.param_overrides`)
sets a top-level parameter with its declared type. VALUE is an expression
converted as in an assignment, so sized/based literals, X/Z digits, negative
values, reals and assignment patterns work; an unsized decimal of any size keeps
its value (an untyped parameter gets the value's bits plus a sign bit). A
`string` parameter takes VALUE as its exact text unless the whole VALUE is a
double-quoted string literal, whose escapes then apply. An enum parameter
accepts a member name even when the member is not visible in the top. A type
parameter takes a data type (`-G T=logic [7:0]`), also when it has no default.
Overriding a `localparam`, an unknown name, an unparsable value or one that does
not convert is an error naming the override.

## Resource limits

| Resource | Limit or behavior |
| --- | --- |
| Packed element or value | 1–1,048,575 bits inclusive; `LLG_SUPPORTED_WIDTH_LIMIT = 1 << 20` is exclusive. Each packed cell uses its actual width. |
| Generated fixed unpacked array | Integral variable arrays: at most 2^44 cells in the product of all dimensions (`LLG_MAX_FIXED_ARRAY_CELLS`), numbered in 64 bits and stored only once written (pages up to 2^27 cells, a hash table above); the frontend limits one array to 2^34 bits, which is lower. Arrays of strings, class handles, chandles, records of them, queues, dynamic and associative arrays (module and class members, automatic variables) and event arrays, above 4,096 elements (`LLG_VALUE_DENSE_CELLS`) keep their elements in pages of 16 that exist once written, under the same 2^44 bound; the frontend limits these to 2^31 bytes of selectable bits ([ki_simb_desc_arrays](../tests/fixtures/sim/feature_completion/ki_simb_desc_arrays/readme.md)). So do packed fixed arrays that are class properties, and fixed arrays nested in values (record members of container elements, of class properties and of automatic records, and queue, dynamic and associative elements) above 4,096 elements (`LLG_DENSE_FIXED_ARRAY_CELLS`), at most 2^32 per level ([ki_simb_desc_arrays_2](../tests/fixtures/sim/feature_completion/ki_simb_desc_arrays_2/readme.md)). Arrays allocated whole when the model starts (real and net arrays, member arrays of records in columns): at most 16,777,216 cells (`LLG_MAX_EAGER_ARRAY_CELLS`). A model that keeps the VPI catalog stores event arrays the same way: the catalog describes a named event array once and makes its element objects when an application asks for them ([ki_simb_big_arrays_3](../tests/fixtures/sim/feature_completion/ki_simb_big_arrays_3/readme.md)). Array manipulation methods other than the reductions take at most 16,777,216 elements (`LLG_MAX_ARRAY_METHOD_CELLS`). Waveforms dump arrays of at most 16,777,216 cells (`LLG_MAX_WAVE_ARRAY_CELLS`): a larger one is left out with a warning, and naming it in `$dumpvars` is an error. VPI: `vpi_get(vpiSize)` of an array above 2^31 - 1 elements is an error that points to `vpi_get64`, an element iteration holds at most 2^32 - 1 elements, and an automatic fixed-size array reached through VPI at most 2^31 - 1. Extents/products are checked before allocation; an over-limit declaration receives a resource diagnostic ([ki_simb_arrays_big](../tests/fixtures/sim/feature_completion/ki_simb_arrays_big/readme.md)). |
| Fixed array used as a value, formal or stream | Integral variable arrays use non-flattened descriptor transport: whole and selected-row copies, equality, conditionals (leaf-by-leaf merge for an ambiguous selector, decision R05-D1), default fills, declaration initializers, array-valued pattern items, pattern-lvalue row scatter and multi-segment/unaligned streams, including runtime `with` ranges, dense rows and nested streams; dense rows also serve as pattern items and scatter targets of descriptor sources (RTL-103). Module, package, function-static and block-static declaration initializers run in the static schedule; automatic block and function arrays initialize per entry. Static, automatic and recursive functions pass such arrays through input, output, inout and ref formals and return them. Arrays of unpacked records whose elements fit the packed limit use the same transport ([RTL-099](../tests/sim_feature_completion/rtl_099.rs) executes 1,048,576 mixed-state records through copies, equality, ambiguous conditionals, function values and an NBA with a bounded model). Records with a member array above the 4,096-cell dense threshold, and records or finite tagged unions wider than 1,048,575 bits, keep each member array and scalar leaf in its own descriptor column: they copy, compare, merge ambiguous conditionals leaf by leaf, match structure and tagged patterns, bind whole values to pattern variables, and pass through module ports and static, automatic and recursive subroutine formals, results and locals, with generated C independent of the member extent ([RTL-101](../tests/sim_feature_completion/rtl_101.rs)). Module, block and subroutine static declaration initializers run column by column in the static schedule, automatic block locals initialize per entry, a uniform member initializer becomes the column's element default, real/string/chandle members travel in a SIM-003 native value next to the columns, and a record call result compares and has scalar members and member-array elements selected inside an expression ([RTL-101b](../tests/sim_feature_completion/rtl_101b.rs); remaining limits in the [known issue](known_issues.md#remaining-non-flattened-fixed-value-contexts)). Reductions, comparisons and `inside` over integral descriptor arrays walk runs of equal cells, so unwritten cells are neither stored nor visited one by one; a reduction whose `with` map does not read the index folds each run in closed form. |
| Subroutine recursion | At most 256 active calls; a further call emits a recursion-limit diagnostic and returns the result type's default. Recursive calls, including through class virtual and virtual-interface dispatch, use heap frames, so their depth does not consume native stack; recursion re-entering through DPI C code does. |
| Read-only helper inlining | At most 32 nested callback calls; deeper emission receives an explicit diagnostic. |
| Scheduler region passes | Default 10,000,000 per time slot; `LLG_ZERO_LOOP_LIMIT` accepts a positive decimal `uint64`. Exhaustion diagnoses a zero-delay loop. |
| Process back-edges | No limit by default: a loop runs to completion however many steps one time step takes (decision SB-D3). `LLG_PROCESS_STEP_LIMIT` sets a limit per process and time step and overrides the `LLG_NONCONVERGENCE_LIMIT` alias. An explicitly set region limit also supplies the process limit when neither process variable is set. Both require positive decimal `uint64` values. Without a limit no step is counted: each check tests one flag set at startup. |
| Concurrent-assertion sequence threads | Default 1,000,000 live pending sequence threads plus attempts across the model; `LLG_SEQUENCE_THREAD_LIMIT` accepts a positive decimal `uint64`. Exhaustion stops the run with an error naming the assertion and time; no attempt is dropped ([SIM-037](../tests/sim_feature_completion/sim_037.rs)). Sequence automata are limited to 1,048,576 states per assertion graph (repetition bodies unroll once per literal bound). |
| Constraint solving per `randomize()` component | Exact BDD up to `LLG_RAND_BDD_BITS` (512) variable bits and `LLG_RAND_BDD_NODES` (1,048,576) nodes, `LLG_RAND_REJECT_TRIES` (4,096) rejection draws, then `LLG_RAND_CONFLICTS` (100,000) CDCL conflicts; a `randc` variable of 17 to 32 bits tests at most `LLG_RAND_CYCLIC_WALK` (67,108,864) positions of its permutation per call. Exhaustion is a run-time error naming the budget, distinct from infeasible constraints (S29-D5). |
| Constraint expansion per `randomize()` call (arrays, objects) | `LLG_RAND_ARRAY_ELEMENTS` (1,048,576) elements of random arrays and `LLG_RAND_EXPAND_NODES` (4,194,304) expanded solver nodes. Exhaustion is a run-time error naming the budget; nothing is truncated. |
| Driver, alias, process, final, event-waiter, procedural-driver and force registries | Size to the design or grow with checked allocation; the former 16-driver and 256-alias ceilings do not apply. |

The required capacity lane executes 16,777,216-element storage in both editions
and an SV whole-array copy at that capacity. Large integral variable arrays share
an immutable default and materialize stable cells only for writes or registrations;
source descriptors and whole-copy operations do not grow with the logical extent.
This execution evidence does not qualify every net/native aggregate or value context. Zero/negative size operands are language errors;
negative range labels are valid. Internal zero-width packed descriptors are empty; native
real values use a separate representation.

## 1. Lexical & preprocessing relevant to simulation

Macros, includes and their edition-specific behavior are counted in §11.

- 🟦 **Lexical base and literals** — Comments, whitespace, ordinary/escaped
  identifiers, operators, sized/unsized binary/octal/decimal/hex integers, X/Z
  digits, underscores, real/scientific and string literals. Signed literals and
  signed declarations retain their resolved meaning. V §§2.1–2.7 **[1995/2001]**.
- 🟦 **Attributes** — Parsed without simulator-specific effects, including
  `(* full_case *)`; VPI lists them as `vpiAttribute` objects of their owners
  (decision A19-D55). V §2.8 **[2001]**.
- 🟦 **Fill literals** — `'0`, `'1`, `'x`, `'z` follow context sizing in admitted
  expressions, assignments, calls and case operands. Self-determined
  concatenation/replication operands remain one bit. SV §5.7.1 **[SV-2005]**.
- 🟦 **Time literals** — Unit-suffixed, signed, sub-femtosecond and scientific
  spellings retain owning-scope units and precision. Ordinary 2009 expression
  values round to that precision; complete delay expressions round separately at
  the delay boundary. SV §5.8 **[SV-2005]**; see §6 for scheduling limits.

## 2. Data types

- 🟦 **Basic Verilog storage** — `reg` scalars/vectors, signed net/reg declarations,
  `integer` and unsigned 64-bit `time`; `%d` respects signed two's-complement
  values. V §§3.2–3.3, 3.8–3.9 **[1995/2001]**.
- 🟨 **SystemVerilog integral storage** — Four-state `logic`, two-state `bit`,
  `byte`, `shortint`, `int` and `longint` retain widths/signs; two-state
  assignments and casts convert X/Z to zero, including selected packed-record
  members. Fixed record nets preserve four-state member storage; two-state or
  native net members reject under SV §6.7. Native/resizable aggregate contexts
  retain their separate limits below. SV §§6.9, 6.11 **[SV-2005]**.
- 🟦 **Net declarations** — `wire`/`tri` share ordinary resolved-net behavior;
  declaration assignments are continuous drivers. `uwire` rejects overlapping
  drivers and supports whole/disjoint constant-selected drivers, undriven Z,
  ordinary ports, same-type aliases, uwire actuals (also concatenated) on inout
  ports and `inout uwire` formals, whose collapsed net keeps one driver per
  bit. Pass-switch terminals are switch-network nodes (§8, bidirectional
  switches). Wired/pull/supply nets and strengths are detailed in §8.
  V §§3.6–3.7; SV §6.6 **[1995/SV-2005]**.
- 🟨 **Memories and fixed unpacked arrays** — Multidimensional storage, signed or
  reversed bounds, element selections, rows, slices, whole copies and overlapping
  self-assignment retain logical coordinates. Whole-array values are SV-only;
  admitted fixed integral calls/ports, patterns and operators have the limits in
  §§3, 5, 7 and 9. Real/shortreal arrays copy, compare numerically, merge
  under an ambiguous conditional (equal elements kept, others 0.0) and pass
  through subroutine formals, results and locals as numeric cells (SIM-005);
  declaration initializers of any dimension (patterns, replications, index
  labels, copies, calls) run as assignments in the static schedule or at each
  automatic entry (`real_array_declaration_initializers`);
  element-wise real-array expressions are limited to 4,096 elements. Native/
  resizable elements remain restricted. Integral arrays
  through 2^44 cells copy, compare, select rows, pass through formals and
  module ports, and stream without packed flattening; arrays of unpacked
  records beyond the packed limit copy, compare, merge, pass through function
  values and publish NBAs the same way (RTL-099). Single records and tagged
  unions wider than the packed limit, or with member arrays above 4,096
  cells, store one descriptor column per member array and scalar leaf and
  move as values the same way (RTL-101), including real, string and chandle
  members, static initializers and call results inside expressions
  (RTL-101b). So does a structure with a member array of 16 cells or more;
  a structure with no packed form keeps such a member as one column of
  integral or `real` cells or, for `string`, handle and record elements, one
  container
  ([record storage by size](sim_performance_tradeoffs.md#record-storage-by-size)). Fixed integral record arrays also
  retain recursive member selections and constant-selected electrical net views.
  V §3.10; SV §§7.4, 7.6 **[1995/SV-2005]**.
- 🟨 **Initialization and lifetimes** — Scalar, fixed integral composite and
  descriptor-backed array initializers, including zero-time calls, run before
  2009 processes in one schedule: each runs after the static declarations it
  reads (directly or through called functions) and otherwise in declaration
  order; 2001 keeps its active-region initialization race. Static
  locals/formals of functions, tasks and blocks initialize once per module,
  interface, generate scope or package, not on first call; automatic storage,
  including descriptor-backed arrays, initializes per activation. SV `const`
  module variables and automatic-function locals retain their initialized
  values; subsequent writes diagnose. Explicit member defaults, recursive array
  defaults and mixed state domains are retained, including the member defaults
  of module and procedural-block records with string, real, handle or
  container members (a default whose value is such a record rejects).
  Module, package and `$unit` string, class-handle, semaphore and mailbox
  initializers, static string, handle, semaphore and native-record locals of
  subroutines and class methods (waiting tasks included), and static class
  properties with any initializer (another property, a call, a constructed
  object) join the same schedule, so later initializers read constructed
  objects and no value depends on first-call order
  ([sim_022](../tests/fixtures/sim/feature_completion/sim_022/readme.md);
  decisions S22-D1, S22-D2, S22-D7). A `fork`-`join_none`, nonblocking assignment or
  nonblocking trigger that executes under a static initializer is a located
  run-time error before any process starts (SV 13.4.4, S13-D5). Any other
  run-time error, `$finish` or `$fatal` under a static initializer is the
  same event as in a process: one that ends the run stops initialization at
  once, no procedure starts, and the run ends as from a process (final
  procedures included after a `$finish` or `$fatal`, S22-D9, and not after an
  error, SD10-D4); any other reports and the run goes on
  ([ki_static_init_errors](../tests/fixtures/sim/feature_completion/ki_static_init_errors/readme.md)). Modifying built-in methods on `const`
  variables and properties are located errors (S22-D4); an initialized block
  variable without `static`/`automatic` is accepted with a warning as static
  (S22-D5). Unsupported native/resizable layouts, oversized records and
  ambiguous/opposite-lifetime captures remain rejected.
  V §6.2.1; SV §§6.8, 6.20.6, 6.21, 10.5, 13.4.4 **[2001/SV-2005]**.
- 🟨 **Real types** — `real`/`realtime`/`shortreal` support scalar/fixed-array
  storage, parameters, scalar ports, value calls, arithmetic, ordinary `case`,
  waits, any-change events and changed-write notification. `ref`/`const ref`
  formals alias real variables, locals, formals, record members and fixed-array
  elements (constant or run-time index) through nested calls, recursion and
  suspension, notifying the cell's waiters on every write; real fixed arrays
  cross input/output/inout/ref formals and results, and are declared in
  processes as in subroutines; fork branches borrow (fork-join) or share
  (join_any, join_none) the activation arrays and array formals they name
  ([ki_simb_defects_4](../tests/fixtures/sim/feature_completion/ki_simb_defects_4/readme.md)).
  Output/inout actuals that
  select a real fixed-array element freeze their selectors before the call and
  copy back into that cell (an out-of-range index reads 0.0 and copies
  nowhere; `real_element_copyout`). Real arrays sort, reverse
  and locate numerically (NaN keys keep their positions); `$sampled` and
  `$past` return exact real samples and `$stable`/`$changed` compare them bit
  for bit (AA-D8,
  [sim_005](../tests/fixtures/sim/feature_completion/sim_005/readme.md)).
  Generic containers support real/shortreal leaves; automatic real storage
  survives admitted blocking mailbox delivery; `with`-keyed `min/max/unique`
  and sorts of real container elements run in the calling frame (SIM-019,
  §7). Refs to real queue, dynamic and associative elements remain rejected
  ([known issue](known_issues.md#real-references-and-real-array-expressions-outside-stable-storage));
  NBAs to automatic reals are illegal. V §3.9 **[1995]**.
- 🟦 **Typedefs and enums** — Simple/packed aliases resolve through the frontend;
  a forward `typedef class` in a module or package only names a later class.
  Enums retain nominal identity, base width and sparse signed declaration-order
  values. `first/last/next/prev/num/name` support wrapping counts, owned names and
  two-/four-state invalid-value defaults. SV §§6.18–6.19 **[SV-2005]**.
- 🟨 **Structures and untagged unions** — Packed members preserve state/sign and
  equal-width union views overlap. Recursive fixed unpacked records/arrays
  support initialization, deep copy and represented packed/real/string/chandle
  leaves. Unequal-width unpacked untagged unions use the maximum packed-member
  extent; unequal-width packed unions reject. Fixed integral record copies,
  array slices and packed member selects retain owned layouts and declared
  bounds. Four-state packed records and recursive fixed unpacked records/arrays
  admit nets, selected continuous contributions and inout connections. Unpacked
  union net members reject under SV §6.7. Native records (fixed unpacked
  records with string/real/chandle leaves, nested records and constant-indexed
  member arrays) are descriptor-backed values in subroutine formals, results
  and automatic/static locals, registered as explicit runtime roots; copies are
  deep except chandles, which stay borrowed foreign pointers
  ([sim_003](../tests/fixtures/sim/feature_completion/sim_003/readme.md)).
  Module and static subroutine native records accept untimed/delayed NBAs,
  including records with container members (decision S07-D5), continuous
  assignments and conditional merges (SIM-004). Fixed arrays of strings, class/chandle
  handles, native records and queues, dynamic or associative arrays (`int
  q[2][$]`) are fixed-size views of the recursive container
  runtime in module, static, subroutine and port storage, with any declared
  range: run-time selects,
  slices, patterns, whole copies, equality, ambiguous conditional merges and
  untimed or `#delay` NBAs act on owned elements, and on members of elements
  (decision S07-D4); an element of a fixed array of queues, dynamic or
  associative arrays is also a whole equality operand, an unpacked
  concatenation item and a function or task `ref` actual, whose changes
  reach the array's waiters as they happen
  ([operands](../tests/fixtures/sim/feature_completion/ki_fixed_view_ranges/readme.md));
  event controls and bit/part selects reach those members,
  and event-controlled NBAs reach record targets (S07-D6).
  Class handles are identity leaves of native records (`r.h.v` reaches the
  object). Run-time indices into native member arrays of subroutine records and
  record elements locate the element at run time, with the same code for any
  array size, at any depth (`nb[1].a[k]`, `r.e[k].a[j]`); module records select
  among at most 4,096 leaves (`NATIVE_MEMBER_SELECT_LIMIT`) through a balanced
  decision tree over the declared indices, because each leaf is its own signal
  or object, unless the member is a column or a container, which is so from 16
  cells
  ([record storage by size](sim_performance_tradeoffs.md#record-storage-by-size)).
  Module records of integral members held as one signal per leaf select a
  run-time element the same way, and a constant selection of such a record
  reads and writes its one leaf
  ([ki_small_record_selects](../tests/fixtures/sim/feature_completion/ki_small_record_selects/readme.md)). A selection of whole records (`r.e[k]`, `r.e[k].inner`) below 16 cells uses that
  tree, for at most 256 elements; in a column or container it is one cell; an index with side effects is evaluated once; packed members of module native records take
  bit/part selects ([sim_007](../tests/fixtures/sim/feature_completion/sim_007/readme.md)).
  Patterns that read their own destination see the old string and handle
  members. Queue, dynamic and associative members of records are their own
  containers in module/static records and companion containers of subroutine
  record values (methods, selects, `foreach`, deep whole-record copies, calls,
  ports, member-wise equality, patterns).
  Records with queue and dynamic-array members are also container and
  fixed-array elements (an element keeps them inside its value; statements
  naming an element's member stage it). An element that is a fixed array of
  records with integral members compares with an array variable, pops into
  one, and its cells read whole at constant and run-time indices; one
  whose cells pass the 4096-leaf limit of a native value is held as one item
  ([ki_simb_defects_13](../tests/fixtures/sim/feature_completion/ki_simb_defects_13/readme.md)).
  A member below a cell of a member array of such an element of a module
  array (`a[1].e[1].q`, `a[1].e[1].v`) is written nonblocking like a direct
  member: queued at issue and found again at the commit. A fixed array of
  records takes a dynamic array or queue of its element type element for
  element after the run-time size check (SV 7.6), for records of integral
  members and records with queue members, and a record element of a
  container compares with a cell of such an array
  ([ki_simb_defects_14](../tests/fixtures/sim/feature_completion/ki_simb_defects_14/readme.md)).
  A dynamic array or queue takes a whole module or class-property fixed array
  of records of integral members or of reals (`d = arr`, `rq = r2`) in three
  statements for any size, pairing elements from the left bound (decision
  S07-D21,
  [ki_simb_defects_15](../tests/fixtures/sim/feature_completion/ki_simb_defects_15/readme.md)).
  Scalar members of a native record
  call result (`f(x).s`, `f(x).n + 1`) and nested record pattern items from
  calls (`'{inner: f()}`) are evaluated through a temporary. Multidimensional
  fixed arrays of strings, handles and native records keep their cells in one
  row-major view: element and row selects, patterns, copies, formals, `%p`
  (nested patterns, rows and slices too; S07-D2), invalid indices per
  dimension (S07-D1) and nonblocking writes work (row equality and rows as
  `ref` actuals reject).
  An index is never truncated (S07-D7): a value beyond 32 bits, an unsigned
  value above 2**31-1 or an X/Z index into an array, queue, string, bit-select
  or indexed part-select is invalid, so a read returns the element default and
  a write does nothing; a select of a two-state vector reads 0 for a position
  it does not have. The same holds for the index arguments of `insert`,
  `delete`, `getc`, `putc` and `substr` (no `int` conversion), and queue slice
  bounds clip whatever their width. Index checks (S07-D15, on by default,
  `--no-index-checks` or `simulator.index_checks = false` to turn off) stop
  the run instead at queue `insert`/`delete(index)` with an invalid index,
  associative reads and writes through an X/Z key, a checked `$cast` into a
  missing element, a `ref` actual that selects no element and a negative or
  X/Z `new[]` size (S07-D17; off, the array becomes empty with a warning).
  `$` may appear in an index expression
  (`q[$-1]`), also of a queue nested in an element (`qq[i][$]`, its selecting
  indices free of side effects). The `wide-index` lint rule warns at such an
  index. Class-property storage of
  container record members, record ports with built-in
  semaphore/mailbox/process members, the `ref` actuals the
  [known issue](known_issues.md#native-record-values-outside-by-value-subroutine-storage)
  lists and automatic block records kept live by a
  re-entered fork remain restricted
  ([known issue](known_issues.md#native-record-values-outside-by-value-subroutine-storage)).
  SV §§6.7, 7.2–7.4 **[SV-2005]**.
- 🟨 **Tagged unions** — Packed and unpacked tagged unions with fixed payloads
  use one finite storage owner: the tag in the most significant bits and each
  member right-justified below it. Construction and checked member access
  support void, two-/four-state and signed integral, packed and unpacked
  record, fixed unpacked array and nested-tag payloads in module storage,
  static/automatic locals, records, unpacked arrays, value, constructor, port,
  input/output/inout, const-ref/ref and NBA contexts, including bit, part,
  indexed-part and element selects of a member with runtime selectors.
  Selected active members are actuals for formals of the member type. Valid
  reads restore the selected member's state/sign; inactive-member reads,
  writes and selects produce source-addressed runtime errors, read X and
  store nothing. Unpacked tagged unions beyond packed capacity keep the tag
  and each member in separate descriptor columns (RTL-101): tagged
  expressions reset inactive members, values copy, compare, merge and match,
  and element reads/writes and whole member-array or record-member copies of
  an inactive member report runtime errors (RTL-101b), reading the member's
  uninitialized value and storing nothing.
  A module or static tagged-union variable with real, string, record or
  class-handle members keeps a four-state tag and each member's own storage
  (SIM-007): tagged expressions, whole copies, checked member reads/writes
  (inactive accesses report and read the default) and `matches`/`case matches`
  with tag, wildcard, binding and packed payload patterns. Subroutine
  formals, results and automatic/static locals hold the same tag and member
  leaves in one native value, with the same checks, tagged-expression
  operands and string/real bindings; conditional operators keep equal
  members under an unknown condition; input and output variable ports link
  the tag and member storage. Elements of one-dimensional fixed, queue,
  dynamic and associative arrays hold the same tag and members in each
  element value: tagged expressions, whole-element copies, push/insert/pop,
  calls, checked member reads/writes and `matches`/`case matches` on
  elements (a checked element access needs an index free of side effects).
  Tagged expressions reset inactive members, and equality compares the
  tags and the active member only. Whole module and static variables take
  nonblocking tagged expressions and copies (value fixed at issue; member,
  resets and tag committed together). Nonblocking member writes (they need
  a commit-time tag check, see Q03), subroutine-storage NBAs, unions nested
  in records or multidimensional arrays, and dynamic payloads reject with
  explicit diagnostics.
  **Q03 (resolved):** SV §§4.9.4 and 10.4.2 fix an NBA's target and RHS at
  issue and perform the member assignment at commit; SV §11.9 requires that
  assignment to be consistent with the tag current then, and SV §7.3.2 never
  stores one member's value under another member's tag. A wrong tag at issue
  reports at issue and queues nothing, also when the member is active again
  at commit: §4.9.4 fixes the values that compute the target, not when its
  tag is checked, so the text also allows that write to commit; reporting at
  issue is llg's reading. A valid issue whose member is inactive at commit
  (another member, void, a narrower member, another nested tag, an
  earlier-committed whole-variable NBA or another process's retag) reports
  `nonblocking write to tagged-union member M ... found an inactive tag at
  commit` and leaves the retagged value unchanged (continuing after the error
  is owner policy; §7.3.2 then allows only the retagged value); a
  same-member or away-and-back retag publishes the issue-time RHS.
  Interprocess races are tested as allowed result sets (SV §§4.6–4.7).
  Pattern matching is covered in §5.
  SV §§7.3, 11.9, 12.6 **[SV-2005]**.
- 🟨 **Strings** — Module/static/automatic byte strings, including strings
  declared in procedural blocks, support copies, casts,
  core methods, `atoreal/realtoa`, formatting, value/reference formals, copy-out,
  returns and collected input/output links. Contents changes feed sensitivity;
  inputs/returns have independent ownership and string values never hold `"\0"`;
  `@(s)` on a whole string or string record member waits for a contents change.
  Untimed and `#delay` nonblocking writes to persistent strings (module, package,
  static subroutine, static procedural-block and module-record members) queue an owned issue-time copy
  in issue order; continuous assignments and output ports driven by `assign`
  re-run on operand changes; conditional operators keep equal values or yield
  `""` for an ambiguous predicate
  ([sim_004](../tests/fixtures/sim/feature_completion/sim_004/readme.md)).
  String bytes and class properties are not nonblocking targets (SV §6.21).
  Event- and repeat-controlled string NBAs execute and a repeated control
  commits after its last event (SIM-014).
  Delayed continuous drivers, automatic monitors and broader aggregate
  combinations remain restricted; automatic
  procedural-block strings, handles, virtual interfaces, events and records
  that a `join_none`/`join_any` fork keeps live while their block runs again
  are locals of each activation, shared with its branches
  ([ki_block_activation_locals](../tests/fixtures/sim/feature_completion/ki_block_activation_locals/readme.md));
  a wait on such a record
  ([known issue](known_issues.md#native-record-values-outside-by-value-subroutine-storage))
  and a fork naming an automatic record of lexical columns
  ([known issue](known_issues.md#unpacked-records-with-dense-member-arrays-emit-per-cell-code)) reject;
  class handles and records declared in a `join_none` branch of a function
  belong to the branch and its receiver's properties are reached through the
  captured receiver, while strings declared there stay limited
  ([known issue](known_issues.md#strings-declared-in-a-branch-of-a-function)).
  SV §6.16 **[SV-2005]**.
- 🟨 **Events** — Scalar/fixed-array declarations, indexed/hierarchical access,
  null/default handles, reassignment and task aliases retain event identity.
  Dynamic, associative and queue event storage (module, subroutine formal and
  local) copies handles, so triggers, waits and `.triggered` follow the event
  through reorder, insertion, reallocation and copies; new elements are new
  events and missing ones read null
  ([sim_006](../tests/fixtures/sim/feature_completion/sim_006/readme.md)).
  Event formals of every direction pass through virtual-interface dispatch
  ([sim_012](../tests/fixtures/sim/feature_completion/sim_012/readme.md)).
  SV §§6.17, 7.4.5, 15.5 **[SV-2005]**.
- 🟨 **Dynamic arrays, associative arrays and queues** — Allocation, resize,
  delete, copy, bounded patterns, generic/nested leaves, associative defaults and
  traversal, queue slices/overflow, collected value-port copies and bit/part
  selects of packed elements (written as one element read/modify/write) are
  present.
  Contents/shape changes notify readers. Containers are values in subroutine
  formals, results and locals (automatic per activation, static per
  declaration), procedural-block locals and class properties (instance
  containers through `this`, handle variables, handle formals and handle
  property chains, with per-object initializers; static ones anywhere); calls copy
  them in and out and pattern actuals build at the call. Unpacked array
  concatenations (§10.10) assign element values and arrays of any kind
  (fixed, dynamic, queue, slices, rows, call results, members) to queues,
  dynamic arrays and fixed arrays (`q = {q[1:$], fa, x}`); an item of a
  run-time size into a fixed target is checked at run time. A
  whole fixed array of strings, handles or records assigned to a dynamic
  array copies element by element (SV §7.6, [ki_uvm_run](../tests/fixtures/sim/feature_completion/ki_uvm_run/readme.md)).
  Declaration initializers accept any whole-container source (`new[n]`,
  `new[n](src)`, copies, concatenations); static ones run in the declaration
  initialization schedule after what they read.
  Elements may be
  fixed unpacked arrays (a cell read and written in place at constant or
  run-time indices, also below record members; whole elements to and from
  fixed-array variables of any cells and patterns, and compared with them
  ([ki_simb_defects_8](../tests/fixtures/sim/feature_completion/ki_simb_defects_8/readme.md));
  index rules in S07-D19), records (whole and member access, push/insert/pop), nested containers
  (written from dynamic arrays, patterns or concatenations, records at any
  depth, and `new[]` at any depth; nested `size()`; below an element of a
  multidimensional fixed array of containers too)
  and identity handles. Associative reads through an X/Z key or of a missing
  entry warn and return the default unless an explicit default is set;
  invalid-key writes warn and do nothing (an X/Z key stops the run while
  index checks are on, S07-D15); an element at any nesting depth accepts
  compound assignment and `++`/`--` as statements and expressions, with
  indices free of side effects, and a string element takes byte reads and
  writes (`sa[k][i]`)
  ([sim_006](../tests/fixtures/sim/feature_completion/sim_006/readme.md),
  [ki_simb_defects_7](../tests/fixtures/sim/feature_completion/ki_simb_defects_7/readme.md)).
  Dynamic arrays and queues assign to each other whole (a dynamic array also
  from a queue slice, `d = q[a:b]`), and records holding
  queue, dynamic or associative members copy them whole, also into a selected
  record member (`w.inner = src`)
  ([sim_019](../tests/fixtures/sim/feature_completion/sim_019/readme.md)).
  A queue or dynamic array nested in an element (`qq[i]`, `sq["k"]`), and a
  queue or dynamic-array member of a record element (`rq[i].m`), takes
  every method, is read or written whole (`row = qq[i]`, `sq["k"] = src`,
  `qq.push_back(qq[0])`, `$display("%p", qq[i])`) and is sliced as a source
  (`t = qq[i][a:b]`) in assignment, call and system-task statements; an
  alternative of a conditional operator of its type (`t = c ? qq[i] : t`)
  binds it only when the predicate selects it
  ([ki_simb_defects_10](../tests/fixtures/sim/feature_completion/ki_simb_defects_10/readme.md)). It is not copied: the statement binds a lexical
  alias to the element's own storage, pinned for the statement, so two names
  of one element in a statement change the same array
  (`sq[a].push_back(sq[b].pop_front())`), a selector may call a function
  (it runs once; `$` in the index of a nested queue evaluates the selection
  once more, decision S07-D20), a use that a call or an assignment operator
  of the statement precedes binds an alias of its own where it starts, so
  its selectors are read after that effect, at every depth (decision EO-D4),
  a bounded nested queue keeps its bound, and a write at the size of a nested
  queue appends
  ([sim_006](../tests/fixtures/sim/feature_completion/sim_006/readme.md),
  [sim_007](../tests/fixtures/sim/feature_completion/sim_007/readme.md)).
  Other expressions (an `if` condition, a loop bound, a `return`, an
  initializer) bind nested elements and record-element members at each
  evaluation; a record declaration initialized from a record element of a
  nested container (`rec_t z = nas["x"][1]`, static or automatic, either
  record storage form) binds it the same way, and a report formatted after
  its statement (`$strobe`, `$monitor`) binds them where it prints. A queue
  or dynamic array in a fixed array inside an element, or in a record's
  member array, is selected with a constant or run-time index
  (`afq[k][i]` of `int afq[int][2][$]`, `rq[0].q[i]`); an index outside the
  fixed range reads an empty array and drops a change (7.4.6)
  ([ki_simb_containers_boundary](../tests/fixtures/sim/feature_completion/ki_simb_containers_boundary/readme.md)).
  A select binds every container level it crosses, so it reaches containers
  inside such a fixed level and fixed levels below a nested associative level
  (`v[k][i][j][x]` on `int v[int][2][$][int]`, `v[k][j][i][x]` on
  `int v[int][int][2][$]`), and a cell of a record variable's member array of
  containers (`r.m[0][k]`)
  ([ki_simb_defects_8](../tests/fixtures/sim/feature_completion/ki_simb_defects_8/readme.md)).
  An associative array in such a fixed array (`v[int][2][int]`), and an
  associative member of a record element (`rq[0].m`, also in a member array),
  moves with whole-element copies, pushes, pops, patterns, call results and
  nonblocking member writes with its entries and its `default:` value; a
  fixed-array variable of queues, associative arrays, strings, records or
  handles copies to and from a whole element (`t = afq[k]`, `q.push_back(t)`),
  and `%p` prints such an element; a pop or a query method called as a
  statement (`void'(qq.pop_back())`, `void'(qq[0].size())`) works on any
  queue, an empty one unchanged
  ([ki_simb_containers_3](../tests/fixtures/sim/feature_completion/ki_simb_containers_3/readme.md)).
  An associative array nested in an element (`int aa[string][int]`,
  `int qa[$][int]`) is bound the same way, so element access costs one lookup
  per level; it takes every method, whole reads and writes, patterns, `foreach`,
  `pop_front`/`pop_back` into a variable and `input` and `ref` actuals, at any
  depth. A nested queue or dynamic array, and a queue or dynamic-array member
  of a container record element, is a `ref` or `const ref` actual of a task
  or function: the formal binds the element in place for the call (a task's
  binding publishes each change as it happens), so a change through another
  name is seen at once and an element removed meanwhile leaves an outdated
  reference (SV 13.5.2,
  [ki_simb_containers_boundary](../tests/fixtures/sim/feature_completion/ki_simb_containers_boundary/readme.md)).
  A class handle indexes an associative array at any nesting level (`int a[C]`,
  `int n[C][string]`, `int w[string][C]`, `int q[C][$]`, `int c[C][C]`) with
  every method, `foreach`, `%p`, patterns with `null` and `default` keys,
  conditional merges and subroutine formals. A derived object is a key of its
  base class's array and `null` is a valid key (7.8.3). The null key comes
  first, then keys by class declaration, then by creation, so traversal
  depends on neither time nor addresses (S07-D9). A key is a collection root
  ([sim_006](../tests/fixtures/sim/feature_completion/sim_006/readme.md),
  [known issue](known_issues.md#class-keyed-associative-arrays-have-explicit-gaps)).
  A chandle index (SV 6.14) has the same forms, ordered by pointer value
  ([sim_040](../tests/fixtures/sim/feature_completion/sim_040/readme.md)).
  `ref` formals of queue, dynamic and associative type alias the caller's
  container variable, including from timed tasks and fork branches
  ([sim_008](../tests/fixtures/sim/feature_completion/sim_008/readme.md)); a
  result or `ref` formal of a container type takes a container declared
  apart with an equivalent type (SV 6.22.2, nested levels included)
  ([ki_simb_defects_9](../tests/fixtures/sim/feature_completion/ki_simb_defects_9/readme.md)).
  Automatic containers that fork branches use are shared with them, and
  event controls and `wait` on them wake on another process's change
  ([sim_010](../tests/fixtures/sim/feature_completion/sim_010/readme.md)).
  A class container property selected through a computed handle (`a[i].q`,
  `f().q`) is read in statements, and in `wait` conditions and event
  controls, which evaluate the handle again with each evaluation and wake on
  what selects it
  ([ki_simb_containers_boundary](../tests/fixtures/sim/feature_completion/ki_simb_containers_boundary/readme.md));
  a report formatted after its statement (`$strobe`, `$monitor`) evaluates
  the handle, and binds a nested element or record-element member it
  prints, each time it prints.
  Outside procedural code (`assign n = h.q.size()`) it is illegal (SV 6.21)
  and rejects.
  Whole record elements compare member-wise (SIM-007, §7) and string-keyed
  index results are string queues (SIM-019, §7).
  Methods are in §7. SV §§7.5, 7.8, 7.10, 7.12 **[SV-2005]**.
- 🟨 **Chandle** — Typed native-pointer null/copy/identity/Boolean operations,
  locals, admitted aggregate/class fields, mixed signatures, returns and
  input/output/inout/ref/const-ref calls are present. Untimed and `#delay`
  nonblocking writes to persistent chandles and module-record chandle members
  store the issue-time pointer, like those to class, mailbox, semaphore and
  process handles and to elements of fixed arrays of them, also with an event
  control ([ki_handle_updates](../tests/fixtures/sim/feature_completion/ki_handle_updates/readme.md)); an ambiguous conditional keeps equal pointers
  or yields null. Chandle ports (including ref ports and records with chandle
  members), packed containment, arithmetic, continuous assignments (including
  of a record with a chandle member) and sensitivity/event expressions are
  language-illegal under SV §6.14, rather than implementation gaps; an event
  control on a chandle rejects with a located diagnostic, while class-handle
  changes are events
  ([sim_013](../tests/fixtures/sim/feature_completion/sim_013/readme.md)).
  SV §6.14 **[SV-2005]**.

<a id="native-record-capability-matrix"></a>

**Native record capability matrix (SIM-003, SIM-007).** Native records are unpacked
records with string, real, chandle or class-handle leaves (§7.2). "yes" means executed by
[sim_003](../tests/fixtures/sim/feature_completion/sim_003/readme.md) or the
module-level fixtures cited above; a task id is the owner of a legal form that
rejects with a diagnostic; "illegal" is an SV rule. Copies are deep, except
chandles (borrowed, §6.14) and class/event handles (identity). Packed
containment of strings/chandles and chandle arithmetic are illegal everywhere.

| Context | Storage / default | Copy | `==`/`!=`, `===` | Member select | Reference | Destruction |
| --- | --- | --- | --- | --- | --- | --- |
| Module/static variable | yes, member defaults applied; initializer from a pattern, copy, call result or conditional | yes | yes, including nested records and member arrays | constant, run-time index (at most 4,096 elements) and packed-member bit/part select: yes | `ref`/`const ref` actual, whole or a constant member/index selection: yes ([sim_008](../tests/fixtures/sim/feature_completion/sim_008/readme.md)); run-time-indexed member: rejected | model close |
| Automatic/static subroutine local | yes (root) | yes | yes | constant and run-time index: yes | `ref`/`const ref` actual, whole record and members: yes ([sim_008](../tests/fixtures/sim/feature_completion/sim_008/readme.md)) | scope exit, cancel, close |
| Input/output/inout formal, result | yes (root) | yes, copy-in/out | yes | constant and run-time index: yes; scalar members of a call result (`f().m`): yes | `ref`/`const ref` formal: a whole subroutine record passes by address, a module, static or block record (or a constant selection of one) binds a specialization of the callee: yes; fixed-array or container element actual, and members of one: a retained reference shares the element ([sim_008](../tests/fixtures/sim/feature_completion/sim_008/readme.md)); class methods take them too, a virtual call through one family per binding; a virtual-interface method through one dispatch entry per binding | scope exit, cancel, close |
| NBA target or source | module record and static subroutine root: yes (untimed and `#delay`), members of fixed-array elements and container members too; automatic: illegal | yes, issue-time copy | n/a | constant: yes | n/a | commit or cancellation |
| Fork branch capture | automatic locals and by-value formals: one shared value for the subroutine and the branches of every join kind, outputs copied out at return ([sim_010](../tests/fixtures/sim/feature_completion/sim_010/readme.md)) | shared, not copied | n/a | n/a | n/a | with the last of the activation and its branches |
| Unpacked array element, slice | fixed arrays of any dimension: yes, elements and rows ([sim_007](../tests/fixtures/sim/feature_completion/sim_007/readme.md)); row equality and rows as `ref` actuals: rejected | yes, elements, rows, constant/indexed slices, patterns, conditional merges, untimed and `#delay` NBAs | yes, element-wise | yes | SIM-008 | owner scope or model close |
| Queue/dynamic/associative element | yes (missing: default), including queue, dynamic-array and associative members ([sim_007](../tests/fixtures/sim/feature_completion/sim_007/readme.md), [ki_simb_containers_3](../tests/fixtures/sim/feature_completion/ki_simb_containers_3/readme.md)) | yes, whole element and push/insert/pop | yes, element-wise, including container members (whole associative arrays of records: rejected, [known issue](known_issues.md#native-record-values-outside-by-value-subroutine-storage)) | constant and run-time element index: yes; container members in assignment, call and system-task statements | SIM-008 | delete, resize, container close |
| Class property | instance property: yes, one value per object with member defaults and a per-object initializer, through `this`, handles and handle chains ([sim_011](../tests/fixtures/sim/feature_completion/sim_011/readme.md)), also with queue, dynamic or associative members, each a companion field of the object ([ki_simb_defects_9](../tests/fixtures/sim/feature_completion/ki_simb_defects_9/readme.md)); static: rejected | yes | yes | constant: yes | SIM-011 | with its object, when the collector reclaims it or at model close ([sim_018](../tests/fixtures/sim/feature_completion/sim_018/readme.md)) |
| DPI argument | sized unpacked structure formal of bit/logic/integral members, nested records and arrays: yes, in the C layout ([sim_040](../tests/fixtures/sim/feature_completion/sim_040/readme.md)); string, real, shortreal or chandle members: rejected ([known issue](known_issues.md#dpi-c-import-limits-sim-040)) | yes, copy-in/out through a thunk-owned buffer | n/a | n/a | n/a | end of the call |
| Process-block local (static or automatic) | yes, including container members, member defaults and call initializers ([sim_007](../tests/fixtures/sim/feature_completion/sim_007/readme.md)); automatic record that a `join_any`/`join_none` fork running again can keep live: rejected ([known issue](known_issues.md#native-record-values-outside-by-value-subroutine-storage)) | yes | yes, including nested records and member arrays | constant and run-time index: yes | `ref`/`const ref` actual, whole or a constant selection: yes ([sim_008](../tests/fixtures/sim/feature_completion/sim_008/readme.md)) | model close; automatic leaves reset at the next entry |

## 3. Modules, ports, parameters, hierarchy

- 🟦 **Modules and hierarchy** — ANSI/non-ANSI headers, positional/named ports,
  instance arrays, `generate for/if/case`, `genvar`, hierarchical/upward reads and
  admitted selected blocking/NBA writes. Constant functions in a generate-loop
  bound and step elaborate three lanes whose values follow a runtime input in
  both selected editions and optimizer modes. Port expressions in module,
  interface and program headers (bit-, part- and indexed selects,
  concatenations, mixed directions, explicitly named ANSI ports) connect each
  part to its bits of the actual; a width difference connects the common low
  bits ([PX-D1 to PX-D4](lrm_decisions.md#port-expressions-bug-sweep)).
  V §§12.1–12.4; SV §§23.2.2.1–23.2.2.2 **[1995/2001/SV-2005]**.
- 🟦 **Parameters and constant elaboration** — Parameters, `localparam`, named/
  positional overrides and `defparam` re-elaboration propagate values and widths;
  overriding `localparam` is illegal. Finite constant functions, type-dependent
  defaults, nominal enums, `type()`, constant queries and folded real/string
  values support finite extents and names. Fixed struct/union and
  unpacked array parameters are read whole, by member and by constant or
  run-time index, with their elaborated value
  ([ki_unpacked_parameters](../tests/fixtures/sim/feature_completion/ki_unpacked_parameters/readme.md));
  one that holds strings or reals is read by element or member, printed by
  `%p`, and, as a structure that constant selectors reach, copied, passed and
  compared whole; a whole array of strings or reals is not copied. Override
  expressions retain their parent scope.
  Parameters declared in procedural blocks, subroutines and methods are read
  like module parameters; a `parameter` of a block, task or function of an
  instance can be a `defparam` target (23.10.2). The final value, also one of a
  `defparam`, gives a parameter without a type and a range its type (6.20.2)
  ([ki_block_parameters](../tests/fixtures/sim/feature_completion/ki_block_parameters/readme.md)).
  A `string` parameter is an argument of a user system task like any other
  parameter
  ([ki_vpi_string_parameters](../tests/fixtures/sim/feature_completion/ki_vpi_string_parameters/readme.md)).
  [Elaboration regression sources](../tests/sim_syn016_elaboration.rs) exercise
  bounded function/type/namespace cases; source presence is not fresh acceptance.
  Constant functions reading `defparam`-affected parameters have
  undefined results under the supplied references. V §§3.11, 10.3.5, 12.2;
  SV §§6.20, 6.23, 13.4.3 **[1995/2001/SV-2005]**.
- 🟨 **Packages and `$unit`** — Qualified/imported/re-exported names, wildcard
  exports, shared variables, dependent initialization, static subprogram state,
  types and typed (including aggregate) constants are represented, and module
  initializers read them regardless of collection order. Package and `$unit`
  strings, queues, associative arrays, records, class handles and static
  subroutine state are one copy for every importer, through `export p::name`
  and `export *::*` chains. Separate/merged unit scope is retained (separate
  units keep same-named `$unit` variables apart; merged ones share them); a
  name redeclared in a package or unit scope rejects.
  Fixed arrays of strings, including multidimensional ones, are package
  storage too (SIM-007); post-2009 forms remain restricted. Package and `$unit` subroutines
  (static and automatic, timed tasks with `ref` formals, class methods and
  static class members of package classes, forks in package tasks) execute
  from every importer (FIN-001 probes). Instance-hierarchical names are not constant-expression operands;
  lexical package references remain distinct. Static initializers run
  packages first in declaration order, then `$unit`, then the design
  hierarchy in post-order (an instance after the instances below it), each
  scope its class static properties (each class at its first declaration, a
  forward `typedef class` included), then its generate blocks (in reverse
  pre-order: nested blocks first, the later sibling or loop iteration
  first), then its own declarations, each of these its constant initializers first and the others
  in declaration order, so a forward read sees the default value of a later
  non-constant initializer; a static local initializes at its subroutine's
  place, a constant one with its scope's constants (decision S22-D8). A
  class of a generate block that elaboration does not instantiate (an
  untaken if or case branch, a block nested in one) does not exist: its
  static initializers, method static locals and covergroups never run or
  count, and the block's gates, calls (`$sdf_annotate`, built-ins a VPI
  application registers), global clocking, VPI objects and unnamed
  primitive numbers are not part of the model either (decision S22-D10). A
  package defined twice (a guarded header compiled on its own and included
  again in another compilation unit; the frontend warns) is simulated once, as
  every reference binds the first definition
  ([ki_uvm_run](../tests/fixtures/sim/feature_completion/ki_uvm_run/readme.md)).
  SV §26 **[SV-2005]**.
- 🟦 **Interfaces and modports** — Concrete storage, instance-local processes,
  parameterized interfaces, member references and modport views are represented.
  `.name` and `.*` connection shorthands retain their resolved links. Modport
  expression ports `.p(expr)` read, write and wake through their expression
  (part-selects, concatenation lvalues, constant and runtime element and
  indexed part-selects,
  inout drivers of interface nets that resolve with other drivers); illegal
  targets and writer conflicts reject. Runtime virtual handles are covered in
  §12. SV §§23.3.2, 25.3, 25.5 **[SV-2005]**.
- 🟦 **Extern and nested modules** — Parameterized declarations/matching bodies,
  same-scope enclosing parameter references, distinct enclosing-instance
  specializations and independently scoped same-named definitions work in both
  compilation-unit modes. Nested instances in selected generate branches use
  explicit ports/parameters; declarations directly inside generate blocks are
  illegal under 2009 Annex A.1.4/A.4.2. Missing bodies, signature mismatches and
  out-of-scope references are diagnosed; 2001 rejects both declaration forms.
  SV §§23.4–23.5 **[SV-2005]**.
- 🟨 **Value ports** — Packed expressions/defaults, scalar-real links and
  collected string/aggregate/container copies have typed value behavior. Fixed
  integral input arrays accept call/conditional/pattern/cast values, slices and
  runtime-selected rows, captured once and scattered in declaration order.
  Explicit/implicit intermediate casts remain effective, including two-state
  conversion followed by a four-state formal; contents and selectors establish
  dependencies. Fixed outputs admit whole arrays, constant rows/slices, aggregate
  values, nested member and member-array targets and instance-array
  distribution; interface modport arrays link through generate and forwarding.
  A variable output target with runtime selects, including a member target
  such as `.a(s[i].lo)`, is an implied continuous assignment: selector changes
  retarget it and unknown selectors write nothing.
  Descriptor-backed arrays (to 16M cells) cross ports as descriptor copies.
  String and native-record value ports carry independent copies, including an
  output driven by a child `assign` (SIM-004). An input string port also
  takes an element of a fixed string array (`.se(arr[1])`) or any string
  expression, followed when it changes, and an output string port drives
  an element of a fixed array, stored as by an assignment each time the port
  changes ([sim_004](../tests/fixtures/sim/feature_completion/sim_004/readme.md));
  VPI gives the element as the high connection (A19-D95). A port of any
  type connected to an element of a queue, dynamic or associative array, and
  any other continuous context (a continuous or net declaration assignment,
  a gate terminal, a delay) that refers to an element or member of a
  dynamic variable, a class object or a virtual interface, is illegal
  (SV §6.21, §25.9) and rejects at the reference in the frontend
  ([ki_continuous_dynamic_reads](../tests/fixtures/sim/feature_completion/ki_continuous_dynamic_reads/readme.md));
  an output port to such an element also rejects at the element when that
  rule is lowered to a warning (SV §23.3.3.2).
  Output targets also written procedurally or by another port, invalid output
  expressions, language-illegal chandle ports (SV §6.14), record ports with a
  chandle or built-in semaphore, mailbox or process member
  ([known issue](known_issues.md#native-record-values-outside-by-value-subroutine-storage))
  and runtime-selected net or inout connections reject. V §12.3;
  SV §§6.5, 7.4.6, 23.2–23.3, 25.5 **[1995/SV-2005]**.
- 🟨 **Reference and inout ports** — Matching packed/fixed-array references and
  collected recursive aggregate/string leaves share storage. Chandle ports are
  prohibited by SV §6.14. Admitted module ref-port packed projections are
  distinct from subroutine ref-actual legality (§9). Inequivalent shapes and
  runtime reference rewiring reject. Fixed bit/part/indexed selections through
  selected module refs retain each intermediate boundary, including packed
  members below fixed-array rows. Blocking writes, mutations, NBA issue-time
  capture and call copy-out use the checked projection. Runtime-selected ref
  connections remain an unsupported binding boundary with unresolved rebinding
  semantics. Whole net-array inout ports, rows and slices join each formal cell
  to its left-to-left actual cell. Dissimilar resolved-net inouts follow §8.
  SV §§23.2.2, 23.3.3.5 **[SV-2005]**.
- 🟨 **Libraries and configurations** — Explicit `--libmap`, repeatable
  `--libfile [library=]path`, `--library-order`, `--default-library`, top
  `module:config`, default `liblist`, cell/instance `use`, nested configurations
  and parameter propagation use ordinary elaboration, including configuration
  `use #(...)` overrides and resets (SV §33.4.3) of cells selected inside
  generate scopes, composed with binds, interface memories and descriptor-sized
  fixed memories crossing configured and bound ports. `%l` prints the bound
  `library.cell` (or `library.$unit` outside a design element) for literal
  and run-time formats (V §13.6; SV §33.7). Without a configuration, the declared library order
  resolves same-named cells, an implementation-defined tie. Library sources follow
  `--compilation-units`: separate mode preprocesses each file alone, merged mode
  shares one preprocessor and `$unit` per library in admission order. Included maps and
  `*`/`?`/`**` patterns expand in sorted order. Matching precedence is explicit
  filename > wildcard filename > trailing-separator directory; explicit library
  assignments override maps. Relative parent paths resolve from the map directory.
  Missing/ambiguous bindings, encrypted IP, foreign co-simulation and unrestricted
  filesystem discovery reject. Per-library `-incdir` paths resolve from the
  containing map, expand wildcard directory matches in sorted order, keep
  declaration order, and search only for that library's sources. The including
  file's directory wins first, followed by global command-line include
  directories and then library directories. This precedence is the pinned Slang
  default where V §13.2 and SV §33.3 do not prescribe a tie rule.
  All include content is admitted before cache-only native compilation;
  invalid or missing directories reject at map admission. In-memory maps select
  logical include directories that hold admitted buffers or are listed in
  `CompileOpts::logical_directories`, which represents an empty directory.
  V §13.2; SV §33.3.
  V ch.13; SV ch.33 **[2001]**.

  Literal and macro-generated `library`, `include`, and `config ... endconfig`
  declarations are admitted in root/included library maps. Conditional compilation,
  macro path lists and macro-generated config delimiters use the same selected
  edition as design sources. Command-line defines seed each map; definitions
  persist in source order within that map, but maps and design source units do
  not inherit each other's local macros. Map `include` opens another map with
  its own macro environment. Compiler `` `include`` inside a map is diagnosed;
  use a map `include` declaration. V §13.2 / §19.3-§19.5 and SV §33.3 /
  §22.4-§22.6 supply the grammar and preprocessing basis. The narrower nearby
  V §13.2.2 / SV §33.3.2 prose is an acknowledged source inconsistency, not a
  claimed IEEE correction.
- 🟨 **Structural bind** — Finite module-type/selected-instance and
  interface-to-interface binds preserve parameters, target-local ports and
  instance identity after frontend snapshot destruction. Selected generate-for/if
  instance paths execute in both optimizer modes, as do interfaces bound into
  module targets and binds into configuration-selected library cells.
  Unknown/primitive/package/class/generate-block targets, port actuals outside the
  target scope and duplicate bound instance names reject; a name repeated across
  module-type and instance binds (which the frontend only warns about) is a
  lowering error. Module injection into an interface or program is illegal. A
  module-type bind target names the definition its own library search resolves,
  an implementation-defined choice when several libraries define that name.
  Programs bind into module types, instance lists and single instances
  (and, by decision S32-D2, into interfaces) and run in the target's context
  ([sim_032](../tests/fixtures/sim/feature_completion/sim_032/readme.md)).
  A checker bound into a module runs in the target's context like a static
  checker instance there (ADV-015); covergroup injection is outside the
  selected scope.
  SV §23.11 **[SV-2005]**.

## 4. Scheduling & processes

- 🟦 **Basic scheduling** — `initial` runs once; ordinary `always` repeats,
  including wait-free bodies. Active/Inactive (`#0`)/NBA work iterates to
  quiescence. Wait-free nonconvergence reports the process location and a nonzero
  status when a process step limit is set and expires (SB-D3). V §§5.3–5.4, 9.9 **[1995]**.
- 🟦 **Parallel blocks** — Named blocks/forks, `fork/join`, `join_any`,
  `join_none`, `wait fork` and `disable fork` have paths. Subroutine and capture
  limits are in §9. V §9.8; SV §§9.3.2, 9.6 **[1995/SV-2005]**.
- 🟦 **Level-sensitive wait** — Packed/real conditions re-evaluate on dependencies;
  constant false/unknown waits stay suspended without blocking other processes
  or time advancement. V §9.7.6 **[1995]**.
- 🟨 **Named disable** — Resolved declaration/instance targets terminate their
  active invocations and clean up lexical activations before copy-out.
  Self-disable is not an early return. Finite local named-block exits are
  represented. `disable` of a task ends all of its active activations,
  recursive task activations disable their own named fork branches, and
  `disable fork` kills branches suspended on delays,
  events, waits over fork-shared automatics, semaphores, mailboxes and task
  calls ([sim_010](../tests/fixtures/sim/feature_completion/sim_010/readme.md));
  class-method blocks and tasks follow CD-D1 (§12). V ch.11 **[1995]**.
- 🟨 **`always_comb` / `always_latch`** — Execute once at time zero after every
  initial and always procedure has started; include transitive function reads
  and exclude written expressions. Fixed arrays (including 65,537-cell
  descriptor arrays, by contents marker rather than per cell), nested record and
  packed members, constant/runtime selectors (including those of a written
  member target such as `s[i].lo`), conditional arms, sequential
  predicates, ref ports (nested, to members and cells), string variables and
  string record members, and aggregate input links contribute dependencies.
  Unchanged results do not notify downstream readers; a closed latch retains
  its value. Branches pruned by the optimizer keep their wake sources. Blocking
  timing and forks reject; delayed NBAs are not rejected merely for their delay.
  Class-property paths, class method calls and direct class-handle reads add
  nothing, not even the handle variable (`h` in `h.x`/`h.f()`/`h == null`)
  (§9.2.2.2.1, decision AB-N2). A member read through a virtual-interface handle (packed
  members, their selects, and unpacked members whole, sliced, as elements or
  as container sizes, also inside called functions through a module-level
  handle) waits on the
  member of the instance the handle binds, re-armed when the handle is rebound
  (S99-D7); handles the arming process cannot evaluate (function formals,
  vif-array elements) and `v.f()` calls are located errors
  ([sim_099](../tests/fixtures/sim/feature_completion/sim_099/readme.md)); dynamic
  container elements and sizes are read through their contents/shape markers
  ([sim_013](../tests/fixtures/sim/feature_completion/sim_013/readme.md)),
  including string and integral leaves of records held in queue, dynamic and
  associative elements, read directly, through a called function or by a
  whole-record copy (`native_container_leaves`).
  SV §§9.2.2.2–9.2.2.3 **[SV-2005]**.
- ✅ **`always_ff` and writer rules** — Requires one event control and rejects
  blocking timing (also in called tasks), forks and extra overlapping writers.
  Blocking data assignments, timing-free calls, delayed NBAs, event triggers and
  force/release are legal. Data changes alone do not wake it, including `iff`
  qualifiers and asynchronous-reset or-lists. Disjoint array cells, rows of any
  width (one interval per row), record or packed members and ref-port targets
  remain separate writers; overlapping procedural, called-function,
  hierarchical, ref-port, positional-pattern, output-port and continuous writes
  are diagnosed within admitted storage. Force/release is an override, not a
  competing writer. Constant rows and
  slices of descriptor arrays bound to output ports are one cell-interval
  writer each ([RTL-099](../tests/sim_feature_completion/rtl_099.rs)).
  SV §9.2.2.4 **[SV-2005]**.
- 🟦 **Final blocks** — Run once after scheduler exit (`$finish`, deadlock or no
  future events), observing committed values and end time. Timing controls,
  forks, task calls, NBAs and deferred strobe/monitor calls reject. `$finish`
  inside a final stops it and skips remaining finals. SV §9.2.3 **[SV-2005]**.
- 🟨 **SystemVerilog regions** — Preponed, Active/Inactive, Pre-NBA/NBA/Post-NBA,
  Pre-Observed/Observed/Post-Observed, Reactive/Re-Inactive/Re-NBA and
  Pre-Postponed/Postponed queues support fixed-point re-entry and immutable
  observation. The reactive set (Reactive through Post-Re-NBA, including `#0`
  Re-Inactive) drains before design work re-enters, and assertion clock edges
  produced by reactive code are evaluated in a further Observed pass of the same
  slot. Internal region callbacks are cancellable with lifetime-stamped
  identities ([SIM-001](../tests/sim_feature_completion/sim_001.rs)). Clocking,
  program and assertion consumers are bounded by §12. VPI time callbacks use the
  PLI regions of Table 4-1 (SIM-043, §12 PLI/VPI bridge). SV §§4.4–4.5
  **[SV-2005]**.

## 5. Procedural statements

- 🟦 **Basic statements** — Sequential/named blocks, `if`/`else`, ordinary
  `case`, `case(1)`, `casez` and `casex`. `casez` treats Z in either operand as a
  wildcard; `casex` additionally treats X as a wildcard. V §§9.4–9.5, 9.8
  **[1995]**.
- 🟦 **Packed assignments** — Whole/bit/part/indexed-part/array-element blocking
  stores and NBA updates. NBAs capture RHS and coordinates at issue time, commit
  in source order and merge only selected bits into current storage.
  V §§9.2.1–9.2.2 **[1995]**.
- 🟨 **Fixed-array assignments** — Whole/selected fixed integral values, slices,
  concatenations, patterns, casts, calls and conditionals capture the complete
  RHS before any store or NBA issue. Overlap, declared element order and per-cell
  conversions are retained. Static task-local arrays and explicitly static arrays
  in automatic tasks retain per-declaration, per-instance storage through NBA
  publication; changed elements notify sensitive readers. Fixed arrays of
  strings, handles and native records copy, slice (constant and indexed),
  merge and take untimed blocking or nonblocking element, slice and whole-array
  writes with issue-time sources (SIM-007); delayed NBAs to them and other
  oversized value contexts remain restricted. Large whole-variable copies
  and descriptor-backed scalar patterns use issue-time snapshots for blocking/NBA
  publication, including sparse index keys, type keys and nonuniform repeats;
  automatic-variable and subroutine-reference-formal NBAs reject. SV §§7.6, 10.4.2, 13.3.2
  **[SV-2005]**.
- 🟨 **Assignment-pattern values** — Positional, member/integer-index, type and
  default keys support admitted fixed arrays/records. Explicit-index > type-key >
  default precedence, last matching type key, immediate row types and recursive
  defaults are retained; semantic duplicate indices and uncovered elements reject.
  Array-valued items supply subarray cells in declaration order and evaluate once;
  only scalar fill values broadcast. Repeated operand positions remain distinct.
  Packed vectors/arrays and structures match their immediate declared element/member
  types, including equivalent non-nominal integral types. Descriptor-backed patterns
  retain sparse defaults and snapshot exceptions without a packed payload; their
  oversized array-valued items are captured once into descriptor snapshots and
  copied as rows, and oversized declaration initializers use the same transport.
  Fixed arrays of strings, handles and native records accept positional,
  declared-index, type and default keys with their declared size (SIM-007). Type/default evaluation
  multiplicity is undefined; value tests do not prescribe invocation counts.
  SV §§10.9.1–10.9.2 **[SV-2005]**.
- 🟨 **Replicated patterns** — Constant counts expand fixed integral arrays,
  nested rows and aggregates in syntactic order. Zero/negative counts, incompatible
  shapes and unsupported resizable values reject in the admitted nonempty
  fixed slice; string and native-record elements replicate as owned copies. Descriptor arrays use sparse fills or loops, with bounded generated
  source for repeated syntax. Replication side-effect multiplicity is undefined. SV §10.9.1 **[SV-2005]**.
- 🟨 **Positional pattern lvalues** — Plain/typed fixed arrays, packed arrays and
  packed/unpacked records deconstruct into nested/selected destinations. Capture
  the RHS and every destination coordinate before scatter writes; earlier stores
  cannot redirect later targets. Blocking and legal persistent NBA targets are
  represented; continuous net, net-array and true-alias leaves retain per-leaf
  resolution. Keyed/default/replicated lvalues, constants, mismatches and
  illegal NBA targets reject. Unpacked-row targets take whole source rows in
  declaration order at any nesting depth, mixed with packed leaves. Oversized
  or descriptor sources, and descriptor row targets, copy rows through one
  snapshot without flattening; small dense rows take their packed images.
  Both cover blocking, NBA and continuous targets. SV §§10.9–10.10 **[SV-2005]**.
- 🟦 **Sequential Boolean predicates** — `&&&` in `if` and `?:` evaluates reached
  clauses once, left to right. Only definite true advances; false or X/Z stops.
  A later false cannot resolve an earlier unknown. Ambiguous `if` takes else;
  ambiguous values use the conditional rules in §7. This is distinct from `&&`
  and timing-check conditions. Dependencies include every clause despite runtime
  short-circuiting. SV §§12.6.2–12.6.3 **[SV-2005]**.
- 🟨 **Pattern matching** — Integral constants, `.*`, `.name`, recursive fixed
  packed/unpacked structures and finite tagged payloads work in `if`/`?:` and
  `case`/`casez`/`casex ... matches`. Whole fixed values admit wildcard/binding
  patterns. One selector capture feeds ordered member checks/filters; successful
  automatic bindings extend to later clauses and the true arm. Cases keep
  first-match/default behavior; `unique` reports zero or multiple matches,
  `unique0` reports multiple matches, and `priority` reports zero matches
  after item filters. A default suppresses zero-match reports. Tag/payload
  comparisons inherit the enclosing case mode; ordinary member access and
  `if ... matches` remain exact. Integral constant patterns also accept whole
  packed structs and untagged packed unions, including nested packed members
  and tagged packed payloads. A packed struct in a matching case retains the
  enclosing case mode; outside `casez`/`casex` it compares X/Z exactly.
  Unpacked aggregates and real values are not integral constant patterns.
  Bindings end at the true arm or case item.
  Fixed structure pattern checks read each member in its own state domain: a
  two-state member in a four-state packed record converts X/Z to zero before
  exact constant comparison (SV §§7.2.1, 12.6). Fixed arrays of structs can
  be bound as complete members; §12.6 defines no recursive array pattern form.
  Finite tagged payload patterns, including unpacked record and array
  payloads, check their tag before payload checks; `casez` wildcards Z tag
  bits and `casex` wildcards X/Z tag bits, so an undefined tag matches only in
  `casex`. Whole tagged bindings retain their type through later `&&&`
  clauses. Wrong tag names and non-tagged sources reject. Whole string/real
  wildcard and binding patterns, and tag/wildcard/binding/packed-payload
  patterns of tagged unions with native members, work in processes and
  subroutine bodies (SIM-007); handle bindings, native record structure
  patterns and dynamic payloads remain restricted
  ([known issue](known_issues.md#native-record-values-outside-by-value-subroutine-storage)). Column-layout record and tagged-union sources beyond packed
  capacity match structure, tagged, wildcard and constant member patterns
  column by column (RTL-101) and bind whole records, record members and
  member arrays to pattern variables by copying columns into lexical storage
  (RTL-101b). SV §§7.3.2, 12.6
  **[SV-2005]**.
- 🟦 **Qualified selection** — `unique`, `unique0`, `priority` diagnose no-match/
  multiple-match with source locations and default/else suppression. `case inside`
  supports wildcard items, ranges, qualified string cases and one selector
  evaluation. SV §§12.4.2, 12.5.3–12.5.4 **[SV-2005]**.
- 🟦 **Loops and jumps** — `for`, `while`, runtime-count `repeat`, `forever`,
  `do-while`, nested `break`/`continue` and subroutine `return`. Continue executes
  the for-step list or condition back edge; break exits the innermost loop.
  For headers support multiple initializers/steps and ordinary HDL function
  steps, including copy-out/ref effects and discarded values. Tasks as steps
  reject; break/return bypass the steps. Function-step and multiple-step cases
  have [edition regression sources](../tests/sim_edition.rs); generated-model
  execution/ownership was not requalified here. V §9.6; SV §§12.7–12.8
  **[1995/SV-2005]**.
- 🟨 **Loop declarations and `foreach`** — Packed/real loop locals preserve
  shadowing and admitted fork captures. Fixed foreach retains mixed packed/
  unpacked dimensions, omitted slots, singleton/implicit vectors, declared/formal
  bounds and signed endpoint guards, including descriptor-backed arrays (to 16M
  cells) traversed in place. Iterators are automatic, lexical and
  read-only. Dynamic/queue and integral/string/class-keyed associative traversal have
  separate paths. Queues and dynamic arrays of queues or dynamic arrays iterate
  one or several dimensions, each bounded by the size of the element its outer
  variables select
  ([sim_019](../tests/fixtures/sim/feature_completion/sim_019/readme.md)).
  Illegal iterator writes reject. Nested traversal takes associative levels
  at any position (`foreach (ad[k, j])`, `foreach (aa[k, j])`), fixed inner
  dimensions, omitted slots (`foreach (w[, j])`), and a selected element
  of any nested level (`foreach (aa["k"][j])`, `foreach (aq[5][i])`,
  `foreach (aaq[1][4][i])`; a missing key iterates nothing,
  [ki_simb_defects_6](../tests/fixtures/sim/feature_completion/ki_simb_defects_6/readme.md)),
  dynamic levels below a string key (`foreach (s[k, i, j])`), the fixed
  levels of a selected element that holds containers
  (`foreach (af[3][j, i])`), a container selected inside a container that a
  fixed level of an element holds (`foreach (v[5][1][0][k])`; a selection
  that calls rejects,
  [ki_simb_defects_9](../tests/fixtures/sim/feature_completion/ki_simb_defects_9/readme.md)),
  and an array selected through a call, a computed
  handle or a selection that calls a function (also by a string key), which
  each bound test and key step of every level evaluates again (decision
  S12-D1,
  [ki_simb_containers_boundary](../tests/fixtures/sim/feature_completion/ki_simb_containers_boundary/readme.md),
  [ki_simb_defects_8](../tests/fixtures/sim/feature_completion/ki_simb_defects_8/readme.md)).
  A `join_none`/`join_any` branch nested in the
  loop body shares the loop's one iterator, an integral index or a string
  key, and reads the value the loop leaves; a loop inside a fork branch with
  no such fork keeps a local iterator (decision S12-D3,
  [fixture](../tests/fixtures/sim/feature_completion/ki_foreach_fork_capture/readme.md)).
  Automatic strings, handles, events and records declared in a loop body
  that a `join_none` fork keeps live into the next iteration are locals of
  each activation
  ([ki_block_activation_locals](../tests/fixtures/sim/feature_completion/ki_block_activation_locals/readme.md)).
  SV §§12.7.1, 12.7.3 **[SV-2005]**.
- 🚫 **Procedural assign/deassign** — Every procedural `assign` and
  `deassign` statement, whatever its target (whole, concatenated, real,
  aggregate or non-numeric variables, and local or hierarchical references
  such as `u.x`, `g[1].v.x`, `$root.tb.u.x` or an upward name), and `assign`
  inside a function or task, stops the run with `unsupported: procedural
  `assign`` (or `` `deassign` ``) `(legacy procedural assign/deassign form) is
  not supported by llg` at the statement (user decision 2026-10-09). Illegal
  targets (nets, selects, streams) keep Slang's own located error. Pinned by
  [adv_032](../tests/fixtures/sim/feature_completion/adv_032/readme.md).
  V §9.3.1 **[1995]**.
- 🟨 **Force/release** — Packed, enumerated, packed-structure and real
  variables, every resolved net kind (`wire`, `wand`, `wor`, `tri`,
  multi-driven), constant bit-, part- and indexed part-selects of nets, constant
  member and element selects of packed-structure and packed-array nets, net-array
  elements, whole unpacked net arrays (every cell, in declared order), true-net
  aliases, in SV2009 elements of static unpacked array variables (dense,
  lazily allocated and record member-array cells in both record storage
  forms, reals) and members of their unpacked-structure elements, and
  concatenations of these, local or through
  hierarchical, generate, instance-array, interface, `$root` and upward paths,
  from processes, tasks, functions, class methods and fork branches. The RHS is
  live: a change of any operand, including another forced signal, re-evaluates
  it at once in the writing process while ordinary drivers and procedural
  writes continue underneath. Forces and releases act bit by bit (a later
  overlapping force replaces only the overlapped bits; a partial release frees
  only the named bits). Release recomputes a net from its current drivers
  immediately; a variable keeps the forced value until its next procedural
  write, except that a variable driven by a continuous assignment or an output
  port holds the driven value when the `release` statement returns: the
  release repeats its continuous drivers in place (SV §10.6.2, CS-D3; a
  delayed assignment gives the value it last delivered to the bits it
  drives, CS-D5). A release through VPI does the same for port copies,
  constants and delayed assignments and schedules an expression driver,
  which delivers its value in the same time step (CS-D4). A force
  outlives the process that applied it (kill, `disable`, task return), and the
  model closes cleanly with forces active
  ([sim_023](../tests/fixtures/sim/feature_completion/sim_023/readme.md),
  decisions S23-D1–D4 in [lrm_decisions](lrm_decisions.md)). An element
  target's index, constant or run-time, is evaluated when the force or release
  executes and the force stays on that element; an invalid index (out of
  range, X or Z) forces or releases nothing, and a forced element keeps its
  value through element, whole-array, nonblocking and `$readmem` writes and
  the ordering methods (decisions S23-D6, S23-D8, S23-D9). Live RHS sources
  include fixed-array elements (the cells themselves) and whole arrays (through
  their contents markers).
  A helper with visible writes, persistent state or descriptor formals is
  evaluated by the force statement and then, while the force is in effect, by a
  per-site guard process into a hidden source the read-only evaluator reads;
  release or replacement stops it (§9). Variable selects, memory words (V
  §9.3.2), dynamic net selects, automatic targets or RHS references, class
  properties, dynamic elements (SV §§6.21, 13.3.2), bit- and part-selects of
  array elements (decision S23-D7) and unpacked aggregates (not singular, SV
  §6.4) are located errors; string, class-handle, chandle and event variables
  are rejected as industry-standard behaviour does (decision S23-D5). Missing:
  members of elements of arrays of records with a real, string, handle,
  event or container member
  ([known issue](known_issues.md#unsupported-force-and-release-targets)).
  V §9.3.2 **[1995]**.

## 6. Timing controls

- 🟨 **Delays and precision** — Integer, fractional, scientific, unit-suffixed,
  parameter and runtime packed/real expressions, function results and task inputs
  are evaluated once for statement/intra-assignment delays. Local precision
  rounding (halves away from zero) precedes 64-bit femtosecond
  scheduling (1fs–100s units, all of which `%t` reports). Sub-precision delays
  round to zero; X/Z means zero. Negative packed values convert to unsigned
  64-bit time before scaling; finite negative reals, constant or runtime,
  convert the same way after local rounding. A real delay without a 64-bit
  tick count (nonfinite or too large) waits one tick with a warning, and an
  integral delay's tick count wraps modulo 2^64 (S01-D1). A blocking delay
  past the last 64-bit time is a fatal error before it is queued (final
  procedures run); a nonblocking update past it takes effect in the current
  slot (S01-D2)
  ([SIM-001](../tests/sim_feature_completion/sim_001.rs)). Continuous/gate delays
  are separately bounded in §8.
  V §9.7.1; SV §§3.14, 5.8 **[1995/SV-2005]**.
- 🟨 **Implicit sensitivity** — `@*`/`@(*)` use call-site body reads, unlike
  `always_comb`'s transitive function reads. Fixed-array elements/contents
  (including descriptor arrays), nested record members, ref-port targets,
  container contents/shape, string variables and string record members, and
  class-handle variables and record members wake admitted readers after
  copies, mutations or resizing; a changed handle store (blocking, nonblocking,
  task output or ref formal, published when the callee returns) toggles the
  handle's change marker, which also drives whole-handle ports and `@(h)`
  (SIM-007). Module process handles publish the same marker (SIM-015).
  Like `always_comb`, `@*` adds nothing for a property read through a handle
  (`h.v`) (SV §9.2.2.2.1), but it adds the handle identifier `h` itself
  (§9.4.2.2), which `always_comb` does not; like `always_comb`, it follows a
  virtual-interface member to the bound instance (S99-D7); explicit event
  controls and `wait` follow them instead (below). Built-in semaphore/mailbox
  handles have no change marker and reject in sensitivity and wait expressions.
  V §9.7.5 **[2001]**.
- 🟨 **Evaluated events** — Packed/scalar-real any-change expressions, packed LSB
  edges, trigger-time `iff`, numeric activation captures and atomic mixed named-event lists are represented. Sensitivity follows operands and eligible helpers,
  not unrelated body reads. Helpers with visible writes, persistent static state
  or descriptor-array formals are evaluated by the waiting process when the
  control is reached and after each dependency change (§9), including lists
  with named events (trigger counts) and real values (IEEE bit
  patterns). Event controls and level waits on class properties (`@(h.x)`,
  `hs[i].x`, `n.next.x`, `posedge h.w[0]`, string and handle properties
  `@(h.s)`, `wait (h.nxt != null)`), static class properties, class storage
  read inside called functions and nonvirtual methods (through class-handle
  formals, `this`, handle properties and module handles; methods' module
  storage reads too), nonvirtual class methods,
  virtual-interface members (`@(posedge v.clk)`), foreign functions and
  selects or qualifiers over a typed task's `ref` formal are evaluated by the
  waiting process, which re-arms on the storage the handle, selector or
  descriptor names after every wake; rebinding a handle variable, element or
  handle property therefore moves the wait, and a null receiver arms on
  nothing. Built-in container and string query methods (`size`, `num`,
  `exists`, `len`, …) are admitted
  ([sim_013](../tests/fixtures/sim/feature_completion/sim_013/readme.md)).
  Real edges (SV §6.12.1), chandles (§6.14) and functions with output/ref
  formals (§13.4) reject as language rules. Array-reading
  helpers in named-event lists with process-evaluated sources, virtual
  methods and helper forms outside §9 reject. A wait or event control on the
  identity of event variables (`wait (k == g)`, `@(k == g)`) rejects at the
  comparison ([known issue](known_issues.md#level-waits-on-the-identity-of-an-event-variable-reject)).
  Per-object container properties (`h.q.size()`, `h.fa[1]`, `h.aa.exists(k)`,
  also inside methods and inherited), mailbox `num()` (module, property and
  callee handles; rebinding a mailbox handle publishes a change), callee
  reads through automatic handle locals that every write binds to one
  re-evaluable handle, and virtual-interface members read in called
  functions through formals, module handles or handle properties wake waits
  and event controls; a container property publishes its changes on its
  object's handle marker only in classes whose property some wait observes.
  Members of an unpacked structure with a string, real, handle or container
  member that is a class property (`wait (h.r.a == 1)`, `@(posedge d.c.r.a)`,
  in methods, through called functions and inherited) or a static subroutine
  variable (`@(r.s)`, hierarchical names, nonblocking stores) are waited on
  through one contents marker per record, which every store into the record
  toggles (blocking, nonblocking at commit, output and `ref` actuals, system
  task targets); the waiter evaluates its expression again and resumes when
  its value changed ([S07-D18](lrm_decisions.md),
  [sim_014](../tests/fixtures/sim/feature_completion/sim_014/readme.md)). Only
  records some wait, event control, `always @*` or `$monitor` reads get a
  marker.
  Reads whose changes no wait can observe still reject with their location
  instead of never waking: semaphore and other mailbox methods, callee reads
  through locals bound to different handles or other expressions (container
  elements, calls), and virtual methods (industry-standard behaviour rejects
  these in `wait` too)
  ([ki_lrm_audit_b](../tests/fixtures/sim/feature_completion/ki_lrm_audit_b/readme.md)).
  V §§9.7.2–9.7.4 **[1995]**.
- 🟨 **Intra-assignment controls** — The RHS is captured before the delay,
  event or repeated-event control. Blocking assignments suspend and resolve
  their destination when the control completes, including selectors, the
  object a class handle names, and whole elements of queues, dynamic,
  associative and string arrays; NBAs resolve destinations at issue and do not
  suspend. String and handle targets, records, real values, automatic and
  recursive task bodies and static-task NBAs are covered, as are whole
  queue, dynamic and associative array targets of blocking controls and of
  event-controlled NBAs; a queue member of a record element of an array
  rejects as such a target with a message naming the form
  ([ki_simb_defects_13](../tests/fixtures/sim/feature_completion/ki_simb_defects_13/readme.md)).
  Repeat counts are
  evaluated once after the RHS: X/Z and nonpositive signed counts do not wait,
  real counts round (SV 6.12.2)
  ([sim_014](../tests/fixtures/sim/feature_completion/sim_014/readme.md)).
  Controls with effectful helpers wait in the blocking process; NBA and `->>`
  forms arm at issue and wait in a detached process outside `wait
  fork`/`disable fork` (§9). A repeated control of a detached NBA (string or
  handle target, or a control the waiting process evaluates) re-arms after
  each event and commits after the last one.
  NBAs to automatic storage, class properties and
  dynamic elements reject as language rules (SV 6.21, 13.3.2). A blocking
  timed write of a bit, part or indexed part select inside a queue, dynamic or
  associative element (`q[i][3:0] = @e v`) captures the value at issue and
  selects the element, key and remaining bits when the control completes
  (`container_element_selects`); its nonblocking form is illegal (SV 6.21).
  Process-evaluated NBA controls on string or handle expressions reject.
  V §9.7.7 **[1995]**.
- 🟨 **Standalone repeated event waits** — `repeat (n) @ev;` is a repeat
  loop around an event wait whose count is evaluated once; X/Z and
  nonpositive signed counts run zero times and real counts round (SV 12.7.2,
  6.12.2). Kill and `disable fork` end a partially counted wait, and a new
  wait counts from zero
  ([sim_014](../tests/fixtures/sim/feature_completion/sim_014/readme.md)).
  V §9.7.7 **[1995]**.
- ✅ **Event controls on string expressions** — `@(fs[2])` on an element of a
  string array, of any container kind, wakes when the element's value changes,
  by a 64-bit digest of the text
  ([sim_014](../tests/fixtures/sim/feature_completion/sim_014/readme.md)).
- 🟨 **Named-event operations** — `->`, `->>` with delay, event and
  repeated-event controls, `.triggered`, `wait_order`, event assignment,
  null and comparison execute. Nonblocking triggers name their event at issue
  and do not suspend the issuer; `.triggered` holds for the time step and is
  false for null (S14-D9); waiting on a null event ends the run (S14-D8);
  declaration initializers (an event, `null`, an event array) execute in every
  scope, whole fixed event arrays assign and compare, queues, dynamic,
  associative and fixed arrays of event queues nest like other containers
  ([ki_nested_event_containers](../tests/fixtures/sim/feature_completion/ki_nested_event_containers/readme.md)),
  and a conditional operator selects an event (SD10-D3);
  events test false only when null; `wait_order` lets its
  first event use the triggered state, and a failure without an `else` is a
  run-time error that ends the run at once, without final procedures
  (S14-D6)
  ([sim_014](../tests/fixtures/sim/feature_completion/sim_014/readme.md)).
  Mixed event lists and event formals of tasks, functions (including
  function-expression calls) and class methods execute. Instance and static
  `event` class properties execute: each object gets its own synchronization
  object at construction and a shallow copy shares the original's
  ([class-defects](../tests/fixtures/sim/feature_completion/ki_class_defects/readme.md)).
  Inout event formals bound to class event properties copy the property's
  handle in at the call and back at return (`class_event_formals`); an
  output event formal starts as a new event and is never copied out
  (decision S13-D3). A `ref` event formal rebinds the property's slot at
  once (`class_event_ref_formal`), also from a fork-join branch
  (`class_event_ref_held`). Function calls in expressions take output,
  inout and `ref` event formals for any result type
  (`event_formals_value_calls`). A function or class method returning an
  `event` returns its result variable's handle, which starts as a new event
  at each call (decision S13-D8); its call is an event handle in
  assignments, comparisons, Boolean tests, event controls and input event
  actuals (`event_function_results`). `.triggered` of such a call rejects
  (SV 15.5.3).
  V §9.7.3; SV §15.5 **[1995/SV-2005]**.
- 🟨 **Cycle delays** — Procedural `##N` repeats the resolved default clocking
  event, including irregular periods; `##0` continues in a step where the
  event already occurred, and a default named by `default clocking cb;` or
  declared in a nested module is resolved per module
  ([sim_033](../tests/fixtures/sim/feature_completion/sim_033/readme.md)).
  A `##n` prefix waits from any time, also away from the event; the drive form
  `cb.x <= ##n v` does not block and counts the target block's own events, so
  it needs no default clocking
  ([sim_034](../tests/fixtures/sim/feature_completion/sim_034/readme.md)).
  A missing default clocking is a frontend error. Assertion sequence delays are
  bounded separately in §12. SV §14.11 **[SV-2005]**.

## 7. Expressions & operators

- 🟨 **Arithmetic** — `+ - * / % **` operate at actual packed widths below the
  resource limit on the legacy and compact value backends (portable and GMP
  kernels). Public 2001/2009 witnesses compare every pair of 13 boundary
  operands (signed minima/maxima, -1, -3, patterns, X/Z) at widths 1, 31, 32,
  63, 64, 65, 127, 128, 129, 8,128 and 8,129 with an independent limb oracle.
  They cover zero divisors, both exponent signs (Table 11-4), oversized and
  X/Z shift counts, mixed-width/mixed-sign assignment contexts and literal
  operands folded by the optimizer, in both optimizer modes. Powers of 0, 1,
  -1 and even bases finish early; other odd bases take one product per
  exponent bit. V §§4.1.5–4.1.6, 4.4–4.5; SV §§11.4, 11.6–11.8
  **[1995/2001/SV-2009]**.
- 🟦 **Bitwise, logical, reduction, shift and relational operators** — `& | ^ ~`,
  XNOR forms, `&& || !`, reduction AND/NAND/OR/NOR/XOR/XNOR, `<< >> <<< >>>`
  and `< <= > >=` retain resolved widths, signs and four-state behavior.
  Ordinary SV `->` short-circuits a known-false antecedent; `<->` evaluates both
  sides. SVA `|->`/`|=>` belongs to the assertion boundary (§12), not these operators.
  V §§4.1.7, 4.1.9–4.1.12; SV §11.4.7 **[1995/2001/SV-2009]**.
- 🟨 **Equality** — `===`/`!==` compare X/Z literally; `==`/`!=` preserve known-mismatch dominance. Fixed integral records and arrays compare immediate
  members from storage, input/const-ref/inout/output/task-ref formals, returns,
  ports, structure nets, casts and conditionals. An invalid index reads the
  element type's uninitialized default, so a two-state member still decides a
  known mismatch. Descriptor-backed arrays compare cell-wise after reshaping or
  two-state casts. Whole dynamic arrays, queues and fixed arrays of strings,
  handles and native records compare element by element at run time (sizes
  must match; strings by contents, handles by identity), and whole record
  elements of containers compare member-wise (SIM-007). `===` on records and
  arrays with real members, including formals, compares each real leaf bit for
  bit (decision R05-D3); a record call result with a real member as an
  equality operand rejects
  ([known issue](known_issues.md#record-results-with-real-members-as-equality-operands)).
  V §4.1.8; SV §§7.4.6, 11.4.5 **[1995]**.
- 🟨 **Conditional values** — Known truth selects one arm, including a vector
  predicate with a dominant known 1. Ambiguous truth evaluates both reached arms
  once. Packed values follow the selected published-table policy: equal 0, 1 or X
  survives; Z/Z and differing pairs become X. Real alternatives return zero.
  Fixed arrays compare immediate elements and unpacked structures compare
  immediate members: known-equal boundaries survive; differing boundaries take
  their type's uninitialized default. Nested rows/records default as whole
  members, not recursively merged leaves; explicit member initializers are not
  fallbacks. A runtime-selected unpacked record with an eight-bit `logic` member
  and a one-bit `bit` member retains these defaults through a persistent NBA:
  unequal data becomes X and the two-state member becomes zero at commit.
  Constant folding and identical-arm simplification keep every reached arm's
  side effects. Descriptor-backed arrays merge cells without packed flattening.
  String, chandle and native-record results follow the same immediate-boundary
  rule: equal strings/pointers survive, otherwise `""`/null; native record
  members merge as wholes, an integral member survives only when known equal,
  a queue, dynamic or associative member merges element by element (decision
  R05-D1), and each reached arm (calls included) is evaluated once (SIM-004). Fixed
  arrays of strings, handles and native records merge known-equal immediate
  elements and default the rest (SIM-007). Queue, dynamic-array and
  associative-array operands (packed, string, record and nested-container
  elements, bounded queues, call arms) assign the selected arm for a known
  condition; an ambiguous one merges element by element to the larger size
  or the union of the keys, an element only one arm has merging with the
  element default (decision R05-D2,
  [rtl_005](../tests/fixtures/sim/feature_completion/rtl_005/readme.md)).
  V Table 28; SV Table 11-20, §11.4.11 **[2001/SV-2009]**.
- 🟦 **Concatenation, replication and selection** — Preserve order and
  self-determined widths, including singleton-concatenation unsigned/fill
  boundaries. Packed multidimensional, bit/part/indexed-part chains beneath
  fixed-array elements and on whole packed signals, nets, ports, locals, formals,
  aliases and modport expression ports support constant/runtime indices; a
  range or element select addresses whole elements of its dimension, including
  packed arrays of structures and unions. Out-of-range/X/Z reads
  produce X positions; writes affect only in-range positions. Ordinary part
  selects remain unsigned; an element select keeps its element type's sign.
  Members of packed-array elements (`ps[i].f`, `w[i][j].s.f`, `q[k][i].f`,
  `h.arr[i].f`) and their sub-selects read, write, drive ports and nets, force
  and wait through the same element chain; a tagged-union member of such an
  element rejects
  ([known issue](known_issues.md#tagged-union-members-of-packed-array-elements)). V §§4.1.14, 4.2.1–4.2.2 **[1995/2001]**.
- 🟦 **Packed strings and sign conversion** — Eight-bit ASCII vectors support
  literals/escapes, assignment, comparison, concatenation and padding/truncation.
  `$signed`/`$unsigned`, resolved sign/self-determined width rules and X/Z
  semantics are retained; identity/copy preserves Z. V §§3.1, 4.2.3, 4.4–4.5
  **[1995/2001]**.
- 🟨 **Real operations** — Admitted arithmetic, relational/logical/conditional,
  numeric casts and ordinary `case` comparisons have paths. Real-to-integral
  conversion rounds half away from zero and keeps the low target bits;
  nonfinite reals convert to 0. Bitwise, reduction, shifts, concatenation,
  case equality of a real operand, real selects, real edge descriptors and
  `$rose/$fell` of reals reject as illegal. Case equality of real fixed arrays
  compares element bit patterns (decision R05-D4). V §4.1.1 **[1995]**.
- 🟨 **Static and dynamic casts** — Typed, size and sign casts preserve width,
  state and conversion boundaries in admitted scalar/vector and fixed contexts.
  `$cast` supports packed/real values, enum membership against the complete
  source value and nominal class checks. Selectors and the source are evaluated
  once and only a successful cast writes; a failed task-form `$cast` is a
  run-time error that ends the run (final procedures run after an enum
  failure, not after a class one), and a null class source casts to null
  (S11-D1, S11-D2). Non-singular destinations reject. Fixed bit-stream casts are
  described below; descriptor-backed arrays reshape and clear X/Z for two-state
  targets before comparison or storage. A real or shortreal source of an enum
  `$cast` converts as to `int` before the membership check (decision S11-D3).
  Unpacked aggregate destinations are not singular and nets are not variables
  (SV 6.24.2). A string destination takes a string and fails every other
  source; a string source converts to a packed value. An element of a queue,
  dynamic or associative array is written through its ordinary assignment only
  when the cast succeeds; a class or enum element whose outcome depends on the
  run time binds first and stops at a missing element, a fixed-array index
  out of range and an X/Z index or key (S11-D5, S11-D6; with index checks off
  it warns, writes nothing and returns 0, S07-D15); a
  nested destination (`qq[i][j]`) binds and creates every level, outermost
  first. The store path is fixed at compile time by destination kind (a
  storage slot takes a direct store, every other destination its assignment),
  with no fallback or retry.
  SV §6.24 **[SV-2005]**.
- 🟨 **Mutating operators** — Prefix/postfix `++/--` and `+= -= *= /= %= &= |= ^=`
  plus shift assignments capture an admitted whole/member/selected/fixed-array
  target once, perform one store and return the appropriate expression value,
  including nested fixed module-ref projections. Call-valued indices,
  record/interface/hierarchical receivers and right-hand sides run once in
  procedural code, automatic and static functions, and functions called from
  continuous assignments and port expressions; widths, signs, X and overflow
  follow the operator at the target's width. Packed state conversion and real
  targets are represented. Whole properties of a call-valued class handle
  (`get().v++`, `get().r += 1.5`, `y = get().v++`) mutate with the handle
  evaluated once
  ([rtl_006](../tests/fixtures/sim/feature_completion/rtl_006/readme.md));
  elements of an unpacked array property of one read, write and take compound
  assignments ([ki_audit](../tests/fixtures/sim/feature_completion/ki_audit/readme.md));
  packed selects of such a property as targets reject
  ([known issue](known_issues.md#selects-of-properties-of-computed-class-handles)).
  A simple or compound assignment nested in an expression runs before the
  other operands of its full expression (decision
  [EO-D1](lrm_decisions.md#operand-evaluation-order-operand-order)) for every
  target kind: fixed-array elements, slices and whole arrays, records and
  members, queues, dynamic and associative arrays and their elements, class
  properties and property-array elements, strings and class handles
  (`lrm_decisions/EO-D1_nested_assignment_targets`); one whose target is a
  string, a handle, an unpacked value, a container element or a class
  property select rejects in an operand that `?:`, `&&`, `||`, `->`, `inside`
  or a `with` clause may skip or repeat
  ([known issue](known_issues.md#nested-assignments-in-operands-that-may-be-skipped)).
  Non-lvalues, continuous/port mutation expressions and unsupported
  aggregates reject. SV §§11.3.6, 11.4.1–11.4.2 **[SV-2005]**.
- 🟦 **Wildcard equality** — `==?`/`!=?` treat RHS X/Z as wildcards. Remaining
  LHS unknowns yield X unless a known mismatch decides the result; common-width
  and signed extension apply. SV §11.4.6 **[SV-2005]**.
- 🟨 **Set membership** — `inside` supports scalar/range/wildcard and admitted
  real/string contexts. Fixed-array values, including calls, conditionals, casts,
  rows and members, are captured once and traversed with leaf signedness intact.
  Stored arrays and selected rows, including descriptor-backed storage, are
  traversed cell by cell in one loop (small dense whole arrays unroll); an
  unknown row selector reads default elements. Packed dynamic/queue/associative
  storage has separate traversal. Packed values
  are single set items; casts are not bypassed; unpacked structures are illegal
  member bags. Definite matches dominate an X fallback. Class-handle and
  chandle selectors compare identity with each handle item or `null`
  (`sim_019/handle_inside`, decision R14-D1), also in arrays. Arrays of strings
  (decision R14-D2), reals and handles, nested containers, their elements and container-valued
  expressions are traversed (`sim_019/string_inside`, `inside_arrays`); slices of nested
  containers reject explicitly
  ([known issue](known_issues.md#set-membership-items-outside-packed-storage)),
  as do over-limit payloads. A set with a member that has an effect is
  scanned member by member, reading the value again before each member, a
  value selected through a computed handle with the handle evaluated again
  (decision [EO-D2](lrm_decisions.md#operand-evaluation-order-operand-order),
  `lrm_decisions/EO-D2_inside_value_handles`).
  SV §11.4.13 **[SV-2005]**.
- 🟨 **Fixed reductions** — `sum/product/and/or/xor`, optional parentheses and
  lexical `with` maps support immediate integral elements and admitted fixed-row/
  record maps. Result width/sign comes from the element/map, not the destination;
  first-element seeding preserves singleton X/Z. Maps may capture automatic
  locals/formals and distinct nested iterators. `index`, `index()`, `index(1)`
  and checked dynamic dimensions address the live fixed unpacked iterator
  with declared bounds. Selected last-dimension rows, including descriptor-backed
  rows, reduce cell by cell in place. Packed, higher and unvisited dimensions reject;
  native/string/real/resizable maps also reject. Receiver capacity is defined above;
  a map whose item is a row wider than the packed limit rejects.
  SV §§7.12.3–7.12.4 **[SV-2005]**.
- 🟨 **Fixed ordering** — `reverse()` moves immediate integral/fixed-record
  elements in declaration order; rows move whole. `sort()`/`rsort()` accept
  integral elements or fixed row/record `with` integral keys, preserving
  signed/enum keys and non-key fields. Selected receiver coordinates are
  captured once. Each element's key is evaluated once from its original
  position, so `item.index` names the element's own index, before any element
  moves. Stored receivers of more than 16 elements, descriptor-backed arrays (to
  16M cells), selected rows and rows of oversized arrays reorder in place with a
  stable O(n log n) cell-wise loop and per-cell publication; smaller receivers and
  packed-value locals/formals use a straight-line schedule. A `with` key over a row
  wider than the packed limit rejects. Automatic locals/formals are represented. Reverse qualification covers
  1/2/3/17 elements, negative/reversed bounds, selected 2-D/3-D rows, unpacked
  records, input/inout/ref formals, and settled reader notifications in both
  optimizer modes; SV2001 rejects the method. Integral `with` keys may query the
  live iterator's declared index on ascending, descending and row arrays.
  Sort/rsort qualification covers signed and unsigned integral and enum elements,
  packed and unpacked record maps, repeated keys, ascending/descending bounds,
  singleton arrays, zero-time function calls and selected automatic/formal rows
  in both optimizer modes; SV2001 rejects fixed ordering. Repeated-key stability
  and X/Z key order are unspecified. Reverse `with`,
  const-ref receivers, record sorting without a key and incompatible maps
  are outside this fixed integral profile and reject. Stored one-dimensional
  packed and real fixed arrays copy once into a queue for `find*`,
  `min/max`, `unique*` and `shuffle`; index results and `item.index` report
  declared indices, and shuffle stores the permutation back in declaration
  order. Fixed arrays of string, record or handle elements are containers and
  use the resizable-container methods
  ([sim_019](../tests/fixtures/sim/feature_completion/sim_019/readme.md)).
  Selected last-dimension rows of multidimensional packed and real arrays
  (`m[i].find(...)`, `c[i][j].min()`, `m[f()].shuffle()`) copy the row the
  same way, with row selectors evaluated once
  ([sim_019](../tests/fixtures/sim/feature_completion/sim_019/readme.md)).
  Whole multidimensional receivers reject these methods (other simulators
  reject them too). Stored real/shortreal arrays and rows
  `sort`/`rsort`/`reverse` in place by one numeric runtime reorder (stable;
  NaN keys keep their positions); a real `with` key rejects (SIM-005).
  SV §7.12.2 **[SV-2009]**.
- 🟨 **Resizable-container methods** — Packed reductions/`with` callbacks,
  locators, min/max/unique result queues, sort/rsort/reverse/shuffle are present.
  Queue/dynamic `sort`/`rsort` evaluate each `with` key once in index order, then
  stable merge-sort in O(n log n); elements with an X/Z key stay in place.
  `min`/`max` order an element or key with an X/Z bit below every known value,
  so the extreme does not depend on the order of the array (S07-D13, both the
  callback runtime and the generated loop).
  Where the packed/real callback runtime cannot express a method (string,
  record, handle or nested-container items, real or string keys, `with`
  expressions that read automatic state or call subroutines, string-keyed
  index results), locators, `min/max`, `unique*`, keyed `sort/rsort` and
  reductions run as one loop in the calling frame: the `with` expression is
  evaluated once per element in index or key order, results are gathered by
  position into typed queues (string queues for string keys), `unique` hashes
  its keys in one pass and keyed sorts are O(n log n). Real keys compare
  numerically, strings lexically and handles by identity
  ([sim_019](../tests/fixtures/sim/feature_completion/sim_019/readme.md)).
  A popped class handle selects its properties (`q.pop_front().v`,
  [rtl_006](../tests/fixtures/sim/feature_completion/rtl_006/readme.md)).
  Methods on nested container elements run on the element in place
  in assignment, call and system-task statements, which also pass such an
  element whole to input formals (`f(qq[i])`, `nested_element_arguments`;
  §7 resizable containers);
  generated loops over wildcard-index arrays reject. `shuffle` draws from the calling thread's random stream
  ([sim_028](../tests/fixtures/sim/feature_completion/sim_028/readme.md)).
  SV §7.12 **[SV-2005]**.
- 🟨 **Bit-stream casts and streaming** — Fixed arrays/nested records, selected
  rows/members, call results and admitted ref/const-ref projections preserve
  state conversion and non-dividing/type slice sizes within packed capacity.
  Oversized streams of integral arrays, selected rows, call results, `with`
  ranges (constant, runtime or partly out of range), dense arrays and rows,
  packed values and nested streams support multiple segments and unaligned
  slice sizes through a lazily read stream image without flattening
  ([RTL-103](../tests/sim_feature_completion/rtl_103.rs)); the RHS is
  snapshotted before publication, and a runtime-sized stream larger than its
  target is a run-time error. Packed and bounded
  dynamic/queue-element streams capture one RHS, then publish destinations in
  stream order with overlap-safe snapshots. A stream assigned to a wider fixed
  target is left-aligned and zero-filled on the right; oversize streams reject.
  Unpacking into fixed-size targets consumes the leftmost required bits, also
  for `<<` with runtime ranges; with a queue or dynamic-array target, selected
  or not, a `<<` unpack reverses the whole source first and the targets take
  it in order (S20-5); undersized sources reject.
  `with` follows slice/declaration order, including descending arrays and `-:`
  ranges, and requires a one-dimensional operand: model and descriptor arrays,
  ref/const-ref formals, automatic locals, members, rows and call results. A
  source range past the bounds streams element defaults; a target range past
  them writes the in-range part and reports an error. Fixed destinations,
  including runtime `with` ranges, accept nonblocking streams with issue-time
  sources and selectors. Mixed and resizable destinations use a
  [blocking-only assignment path](../src/sim/codegen/lowering/containers/streaming.rs);
  with several resizable destinations the first unselected one is greedy and
  later unselected ones are emptied (SV §11.4.14.4).
  Strings, dynamic arrays, queues, associative-array sources, nested
  containers and structs with string or resizable members stream through a
  runtime-sized bit stream (`llg_bitstream_t`) that is not bounded by the
  packed width, as sources, unpack targets and bit-stream casts in both
  directions; a stream assigned to a dynamic array, queue or string resizes it
  (left-aligned, zero-filled), as does a whole unpack into one, strings drop
  zero bytes, explicit casts to dynamic types need whole elements, a `<<`
  unpack reorders the consumed bits as a pack does (blocks sliced from the
  right), and a `<<` unpack into fixed-size targets resolves `with` extents
  before reordering the consumed bits. Queue operands (plain or
  `with`-selected) of oversized descriptor streams and oversized whole fixed
  unpack targets use the same segments
  ([SIM-020](../tests/fixtures/sim/feature_completion/sim_020/readme.md),
  decisions S20-1 to S20-6 in [the register](lrm_decisions.md)).
  Output copy-out from a task or void-function call statement unpacks into
  runtime or out-of-range `with` targets with selectors evaluated at the
  copy-out (decision S13-D1), and
  elements mixing two-state and four-state members convert member-wise
  (RTL-103). Nonblocking, copy-out or fixed-target right-to-left selectors
  that read an earlier target of the same unpack, and such targets of a function call inside
  an expression or of an intra-assignment-delayed assignment, reject.
  Compound streaming assignments are outside the assignment grammar
  (SV §11.4.14.3, Annex A.6.2). Fixed-size cast mismatches, unpacked-union
  bit-stream casts, real/chandle/event operands, associative destinations and
  unsupported reference combinations reject; class objects, casts into structs
  with resizable members and nonblocking unpacks into whole resizable or string
  targets are llg limits
  ([known issue](known_issues.md#bit-stream-limits-sim-020)).
  SV §§6.24.3, 11.4.14 **[SV-2005]**.
- 🟨 **Let expressions** — Expansions bind free names and defaults in
  declaration scope, take positional, named, default and typed actuals,
  re-evaluate operands at every use, and return numeric and fixed packed,
  unpacked and descriptor-backed aggregate results in procedural, continuous,
  comparison and declaration-initializer contexts in SV2009, while V2001
  rejects the syntax. Free names and defaults never capture a caller's local
  of the same name, actuals bind at the use and formals shadow outer names,
  including package, `$unit`, block and task lets (S22-D6). Lets in
  concurrent assertions (with sampled-value functions), string, real,
  handle-member and container-method bodies execute. Recursive lets reject.
  SV §11.13 **[SV-2009]**.
- 🟨 **Operator overloading** — `bind <op> function` declarations in module,
  interface, program, package, compilation-unit, generate, block and
  subroutine scopes resolve `+ - * / % **`, unary `+ -`, `++ --`,
  `== != < <= > >=` and `=` where the built-in operator is illegal for the
  operand types; legal built-in operations keep their meaning. A resolved use
  is an ordinary call to the function found from the use's scope, so oversized
  fixed arrays cross it by descriptor. Exact formal matches win, with the
  integral implicit-cast exception; result types are selected by assignment,
  argument, port, return and cast contexts, and remaining ambiguity requires a
  cast; a relational operand also takes the other operand's type. Declarations
  are visible after declaration and inner ones shadow outer ones; a wildcard
  import makes a package's overloads candidates after the scope's own (project
  ruling in [sim_data_semantics](sim_data_semantics.md)). Statement-position
  compound assignments and increments (expression statements and `for` steps)
  with side-effect-free targets build `A = op(A, B)` and `A = f(A)`;
  prefix/postfix values, compound values and
  side-effecting target selectors bind the target once and yield the new or
  old value. Operands and results may be records with string, queue,
  dynamic-array and class-handle members (results are independently owned),
  unpacked unions, real/shortreal values and mixed types; native-record
  results also reach input ports and casts to their own type. On native
  records (and, without postfix, fixed values above the packed limit) update
  values are available as the right-hand side of an assignment with
  side-effect-free target selectors; other once-bound forms on those targets
  report their limit
  ([known issue](known_issues.md#operator-overload-update-values-on-oversized-or-native-targets)).
  A prototype whose operator is already legal for its formal types, with a
  built-in result assignable to its result type, is rejected
  ([S21-D1](lrm_decisions.md#operator-overloading-sim-021)). Bound functions
  follow the ordinary function rules (no time control; nonblocking
  assignments and fork-join_none allowed) and the effect restrictions of the
  context they run in; overloaded calls on native records in `$monitor` or
  event-control callbacks and in concurrent assertions share the general
  limits of those contexts. V2001 rejects the syntax. SV §11.11 **[SV-2005]**.

## 8. Continuous assignments & structural

- 🟦 **Continuous drivers** — Explicit, comma-form and net-declaration
  assignments evaluate from RHS dependencies; constant RHSs run once. Writes by
  functions called from the RHS are procedural (SV §6.5): they may share storage
  with procedural writers but not with a continuous driver. So are writes in a
  class method or other subroutine a process calls: a write to a variable that
  a continuous assignment or an output port drives is a located error at the
  write (SV §23.3.3.2, decision A21-D8,
  [ki_illegal_port_writes](../tests/fixtures/sim/feature_completion/ki_illegal_port_writes/readme.md)).
  A target selects only through constants: a variable target with a runtime
  element, bit, part or member-element select is a located error at that
  target (SV §10.2 Table 10-1, decision SB-D2,
  [ki_simb_defects](../tests/fixtures/sim/feature_completion/ki_simb_defects/readme.md)),
  while a variable output port connection keeps its runtime selects (Value
  ports). A constant select of a member of an unpacked-array cell drives and
  reads only its bits (SV §11.5.3), so disjoint member writers stay legal.
  Net targets and gate terminals keep constant selects. A constant selector
  takes the value the frontend folded, constant system functions (`$clog2`,
  `$bits`, `$size`), constant function calls and enumeration constants
  included, in targets and operands alike
  ([ki_simb_defects_2](../tests/fixtures/sim/feature_completion/ki_simb_defects_2/readme.md));
  a constant selector with unknown bits writes nothing (SV §11.5.1, §7.4.6),
  so a net driver through one drives no bit (decision SB-D5,
  [ki_simb_defects_3](../tests/fixtures/sim/feature_completion/ki_simb_defects_3/readme.md)).
  Replication counts and delay values also take the frontend's folded
  constant. V §6.1 **[1995]**.
- 🟦 **Hierarchical continuous assignments** — Module-scope `assign` into a
  net of another instance through downward, multi-level, generate-if/for,
  instance-array, top-name, `$root` and upward paths, constant part-selects of a
  hierarchical net, and (SystemVerilog) a child or interface variable with one
  continuous driver. A second driver of such a variable is a located language
  error (SV §6.5). Pinned in both editions, optimizer modes and value backends
  by [adv_032](../tests/fixtures/sim/feature_completion/adv_032/readme.md)
  `hier_continuous_assign`. V §§6.1, 12.4 **[1995]**.
- 🟨 **Fixed-array continuous assignments** — Whole/selected fixed values,
  slices, conditionals, patterns and function returns capture one RHS per
  activation. Net arrays retain per-cell/per-bit contribution slots. Each
  positional pattern leaf is its own contribution to a net, unpacked-structure
  net or member, net-array cell or selected bits, or true-net alias view,
  beside competing drivers and a changing runtime RHS; leaves need constant
  selects. Oversized sources, including typed patterns, scatter descriptor rows;
  zero-delay drivers of whole descriptor arrays or constant descriptor rows copy
  through the fixed-array owner without flattening. A zero-delay driver whose write changes one of its own operands re-evaluates
  until it settles; nonconvergence stops at a process step limit when one is set. Variable
  storage permits one continuous writer per longest static prefix (member,
  packed-member range, cell, constant row of any width, hierarchical
  variable). Overlapping continuous, ordinary procedural or declaration-
  initializer writers reject; force/release/deassign are not ordinary writers.
  [Continuous-process lowering](../src/sim/codegen/lowering/collection/processes.rs)
  delays each positional-pattern member as its own driver (S2-D7); a
  descriptor-backed member row cannot carry a delay and rejects.
  Net-array declaration delays apply to every element (ADV-002). Dynamic
  topology remains restricted.
  SV §§6.5–6.7, 7.6, 10.3 **[SV-2005]**.
- 🟨 **Resolution and strengths** — Continuous, gate, port and admitted
  hierarchical/fixed-array drivers retain independent contributions. `wire/tri`,
  `wand/triand` and `wor/trior` use their resolution rules; Z is neutral and
  equal-strength wired ties use AND/OR. Supply/strong/pull/weak/high-Z endpoints
  and X uncertainty are retained; a highz endpoint gives one-sided X, and
  undelayed `bufif`/`notif` gates with an unknown enable drive L/H. `tri0/tri1`
  and supplies are pull/supply sources, not post-resolution defaults. `%v`
  reports the resolved strength range (mnemonic, two-digit range, L/H) of nets,
  their constant selects, aliases and net-array cells, and of the bits a
  dynamic bit or indexed part-select of a vector net selects (StX past the net;
  decision T1-D12), and through a port between nets of different widths once
  a reader names its sink's strength (decision T1-D13); strength-only changes
  reach `%v` monitors, and readers that name the net (event controls, implicit
  event lists, `wait`, `$monitor` arguments; decision T1-D8), while edges and
  derived values wake only on value changes. The
  [RTL-012 matrix](../tests/fixtures/sim/feature_completion/rtl_012/readme.md)
  checks every source pair against an exhaustive outcome oracle in both
  editions. Explicit continuous strengths apply at any net width (whole
  vectors, selected bits and parts, net array elements, decision T1-D14);
  on supply nets they reject; gate instance arrays keep per-instance
  strengths. Delayed
  enable gates drive L/H too (decision T1-D1); VPI reads these strengths
  through `vpiStrengthVal` (decision A20-D21); charge and resistive contexts
  are outside this row (`trireg` and the resistive
  MOS primitives are unsupported by design).
  V §§3.4, 3.7, 6.1, 7.9–7.13, 17.1.1.5; SV §§10.3.4, 21.2.1.5 **[1995]**.
- 🟨 **Dissimilar inout collapse** — Admitted whole/selected/concatenated packed
  and fixed net-array row/cell connections use the directional port-type table
  through any depth. The winning declaration supplies resolver, default and
  propagation delay, including no delay. Parent links precede descendants, and
  each hierarchy depth is one batch independent of instance and port order:
  edge winners reduce to the types no other winner strictly dominates, and a
  same-depth warning-only tie selects the first in the decision R11-D1 order
  (wor, then tri0 and tri1, then wand) with a located warning. A uwire actual, concatenated uwire actual or `inout
  uwire` formal collapses with one driver per bit (SV §6.6.2). `trireg` (unsupported by
  design) remains unsupported; a pass switch joins the collapsed nets, so a
  port is one switch node and never reduces strength (ADV-005); a net-array
  declaration delay follows the same winning-declaration rule. Oversized net
  arrays still expand per cell (known issue). Whole input and output
  connections between two nets whose sink has drivers of its own (port
  coercion, a second output driver) or a type other than `wire`/`tri`/`logic`
  merge into the same kind of group, VPI models included (decisions A21-D4,
  A21-D6; `--vpi-port-delays` keeps every port separate for VPI port delays);
  constant selects, net-array elements and concatenations of nets merge bit
  by bit with the formal (A21-D5), and a continuous assignment whose
  concatenated target mixes such merged bits with ordinary nets or variables
  drives each operand; net delays and
  `uwire` sides keep a copy (known issue).
  V §12.3.10 / Table 45; SV §§23.3.3.1, 23.3.3.6–23.3.3.7 / Table 23-1 **[1995]**.
- 🟨 **True aliases** — Same-declared-net-type packed networks, fully indexed
  fixed net-array elements, multidimensional/static indexed projections and
  constant member selects of packed and unpacked structure nets (a local
  frontend patch admits the A.8.3/A.8.5 `constant_select` members) share
  force/release, dependency and waveform identity, also across inout ports.
  Ascending declarations with `+:`/`-:` selections preserve physical bit
  pairing. Dissimilar port rules do not relax alias type rules.
  Self/duplicate/overlapping/variable/incompatible/width-mismatched aliases,
  runtime selects, hierarchical (cross-scope) references and unmapped writes
  reject. A delayed driver split over alias groups is one vector driver
  (S2-D6); aliased nets with different net delays take the first aliased
  member's delay (S2-D8).
  SV §10.11 **[SV-2005]**.
- 🟨 **Continuous, gate and net delays** — Constant single/rise-fall/turn-off
  delays, with min:typ:max values selecting the typical value (S2-D1) or the
  value `--delay-select min|typ|max` names,
  schedule captured Active-region inertial updates for admitted whole,
  constant-selected and fixed-array-element drivers. A one-bit target follows
  the from/to table; a wider target takes one delay for its whole value
  (S2-D2). A concatenation, or a target split over alias groups, is one
  vector driver with its delay applied once (S2-D6); each assignment-pattern
  member is its own delayed driver (S2-D7). Net propagation delays apply after
  resolution to the whole vector, or to each separately driven part, with the
  delay selected by the new least significant bit (S2-D3); a driven net with a
  net delay starts x (S2-D10); a declaration assignment's delay is that
  driver's own (S2-D5). Delayed drivers, net-array elements included,
  start X on the bits they drive (S2-D4). Changed pending
  results cancel; unchanged results retain deadlines; returning to the current
  value cancels without replacement. The
  [ADV-002 fixtures](../tests/fixtures/sim/feature_completion/adv_002/readme.md)
  run both editions, optimizer modes and value backends. A net-array
  declaration delay is the net delay of every element, including elements
  reached through inout ports and aliases. SystemVerilog runtime-valued
  driver, gate and net delays use the values current when an update is
  scheduled or the net changes (S2-D9); Verilog-2001 rejects them (V §7.14.1).
  Aliased nets with different net delays take the first aliased member's
  delay (S2-D8); a runtime net delay with another declared delay on its net
  rejects, as do delayed pattern members
  that are descriptor-backed variable rows; unsupported terminals remain
  restricted.
  V §§4.3, 6.1.3, 7.14; SV §§10.3.3, 11.12, 28.16 **[1995]**.
- 🟦 **Logic and pull gates** — `and/nand/or/nor/xor/xnor/buf/not/pullup/pulldown`
  use typed terminals and independent output drivers. Pullup/pulldown values
  and an undriven Z net have a dual-edition public-CLI witness in both modes.
  Multi-output buf/not,
  input expressions/constants, selected/hierarchical references, mixed-width
  normalization and built-in instance arrays are represented; no blanket equal-width or 64-terminal limit applies. Outputs need an admitted packed structural
  target; real/invalid terminals and incompatible driver contexts reject.
  V §§7.1–7.3, 7.8 **[1995]**.
- 🟦 **Tri-state gates** — `bufif0/1` and `notif0/1` normalize enabled data-Z to
  X, drive Z when disabled and retain the gate's unknown-enable truth behavior.
  V §7.4 **[1995]**.
- 🟨 **Combinational UDPs** — Scalar tables/instances and primitive arrays admit
  `0/1/x/X/b/B/?`, treat input Z as X, return X for unmatched combinations and
  reject conflicting overlapping rows. Scalar terminals may select bits of
  vectors, packed/unpacked array elements (including descriptor-backed arrays
  above the packed limit), structure members, hierarchical names, constants and
  expressions; outputs may drive selected bits, net-array cells and
  hierarchical nets. Instance arrays slice whole vectors, part-selects,
  concatenations, literals and expressions, including multidimensional and
  unpacked-net-array connections. Independent drivers, legal strengths (`%v`)
  and delay2 inertial delays are represented. Each definition of up to 10
  inputs evaluates through one dense index lookup with inputs read in place.
  The SYN-031 and RTL-020 matrices run both editions, both optimizer modes and
  both value backends. Invalid port lists, row widths, terminal counts and
  vector/aggregate terminals are diagnostic boundaries (scalar-only by
  definition). An output on one cell of a large net array costs only that
  cell (200,000 cells: 21 KB of `model.c`); thousands of driven cells share
  the per-cell code cost of driven net-array cells ([known issue](known_issues.md#driven-net-array-cells-emit-per-cell-electrical-code)).
  Sequential UDPs are the separate row below.
  V §§8.1–8.2, 8.6; SV §§29.3–29.4, 29.8 **[1995/SV-2009]**.
- 🟦 **Sequential UDPs** — Level-sensitive, edge-sensitive and mixed state
  tables run with per-instance state (instance-array elements included):
  current-state fields, `-` (no change), explicit `(vw)` transitions with
  `0 1 x ? b` and the `r f p n *` shorthands; a change matches a level row
  first and then an edge row on the changed input (level dominance), and an
  unmatched combination gives X. `initial q = v;` and `output reg q = v`
  set the starting state, which reaches the output without the instance
  delay. Outputs use the shared gate publication (strengths, resolved nets,
  delay2 inertial delays). Unspecified points are decisions S3-D1..S3-D4 in
  the [LRM decision register](lrm_decisions.md#sequential-udps-adv-003):
  level rows see the prior state, several inputs changing together are taken
  in port order, a Z/X change is no transition, and time-zero inputs start
  from X. Each definition with a next-state table of at most 2^20 entries
  steps through one dense lookup; wider definitions scan their encoded rows.
  Edge rows in combinational UDPs, state fields, `-`, `initial`, arity and
  contradictory entries stop with the frontend's located diagnostic
  ([ADV-003 fixtures](../tests/fixtures/sim/feature_completion/adv_003/readme.md)).
  V §§8.1–8.7; SV §§29.3–29.9 **[1995/SV-2009]**.
- 🚫 **MOS switches and charge storage** — The MOS/CMOS/resistive primitives
  `nmos/pmos/cmos/rnmos/rpmos/rcmos`, every `trireg` net (including charge
  strengths, decay delays and `trireg` ports) stop the run with `unsupported:
  `nmos` primitive (MOS and resistive switch primitives) is not supported by
  llg` or `unsupported: `trireg` net `t` (trireg charge storage) is not
  supported by llg`. V §§3.7.3, 7.5–7.7, 7.13–7.14 **[1995]**.
- 🟨 **Bidirectional switches** — `tran/tranif0/tranif1` and
  `rtran/rtranif0/rtranif1`, single instances and instance arrays (each
  element takes its bit of an array-wide terminal, the LSB going to the
  right-hand index), between scalar nets and constant bit-selects, through
  ports and inout collapse. Each statically connected network is solved
  exactly whenever a driver, control, force or release changes it: strengths
  pass unchanged through `tran*` except supply, which becomes strong, and
  through `rtran*` by Table 28-8 (A5-D6); a node passes only what survives
  its own resolution (A5-D2); an x/z control gives the union of the
  conducting and nonconducting results with its strength range (A5-D1); a
  forced node is a strong source (A5-D3); a `tranif` delay delays the switch
  state, which starts unknown (A5-D4); a net delay on a member net delays only
  its own value (A5-D5). Nets of a network update once per pass and notify
  only real value changes. A solve costs O(nodes + switches) of the
  network part that can conduct, with no iteration limit; an undelayed
  control that is one bit of a net or variable is watched directly (no
  process per switch), and a network that keeps switching its own controls in
  zero time stops with the zero-delay loop error
  ([ADV-005 fixtures](../tests/fixtures/sim/feature_completion/adv_005/readme.md)).
  Wired-logic (`wand/wor/triand/trior`) nets take part: nets joined by
  `tran`/`rtran` collapse into one net of the wired type, and a net reached
  through `tranif*`/`rtranif*` resolves its drivers and arrivals with its own
  type (A5-D7, `wired`). Rejected with their location: a network joining
  wired-AND and wired-OR nets or a wired net and a pull or supply net
  ([known issue](known_issues.md#wired-logic-nets-in-bidirectional-switch-networks)), terminals wider than one bit (or than one bit per array
  element), SDF annotation of a switch, and variables or delays on
  `tran/rtran` (frontend). A strength-only change of a switch node wakes no
  event control (llg wakes event controls on value changes only).
  V §§5.6.5, 7.6, 7.11–7.12; SV §§4.9.5, 28.8, 28.13–28.14 **[1995]**.
- 🟨 **Specify blocks, specparams and simple module paths** — Specparams in
  the module body and in specify blocks give constant values (min:typ:max
  takes typical, or the `--delay-select` value) and stay distinct from parameters (`Db::specparam`); a
  specparam in a parameter value or a declaration range, a use before the
  declaration and a `parameter` inside a specify block (A7-D5) are errors;
  duplicate or overlapping paths are further active paths (A7-D4). Simple
  full (`*>`) and parallel (`=>`)
  paths with 1, 2, 3, 6 or 12 delays select the delay of each 0/1/x/z
  transition (Tables 30-2 and 30-3, negative delays are zero), choose the
  smallest delay among the inputs that changed last and take the larger of
  the path and the distributed delays; a net delay on the destination then
  adds to that (A7-D1). The destination delays the net itself (A7-D2) and
  starts x when driven (A7-D6). The owned Db keeps every specify
  block, path (terminals, connection, polarity, delays) and specify item with
  its stable source node; the generated model keeps a writable per-path delay
  table and reports scheduled path events (`llg_module_path_sets`,
  `llg_net_path_pending`, `llg_net_path_event`). IEEE 1364-2001 rejects a
  destination with two drivers inside the module (14.2.1). Located errors
  reject variable destinations,
  inout destinations also driven outside the module and selects of
  multidimensional packed terminals. VPI walks paths as `vpiModPath`
  objects and reads and writes their delays (VPI-T1)
  ([ADV-007 fixtures](../tests/fixtures/sim/feature_completion/adv_007/readme.md)).
  V §§3.11.3, 14.1–14.4; SV §§6.20.5, 30.1–30.6 **[1995/SV-2009 restored]**.
- 🟨 **State-dependent and edge-sensitive paths, pulse control** —
  `if (cond)` paths read their condition when the destination transition is
  scheduled (least significant bit, x and z true; A8-D1, A8-D2), `ifnone`
  paths apply when no path with their terminals is active (A8-D3), and
  `posedge`/`negedge`/`edge` paths start at the last such edge of the input's
  least significant bit (A8-D4; `edge` is SystemVerilog only) and of the first input of a list
  (A8-D10). Each pair of
  consecutive scheduled destination transitions is a pulse (A8-D8): below the
  reject limit it vanishes, below the error limit it becomes x, otherwise it
  passes. A transition is timed from the value last scheduled and keeps that
  time when the transition before it is cancelled or rejected (CS-D1). Limits
  come from `PATHPULSE$` specparams (path-specific, then
  module-wide, first-terminal rule; A8-D5) or from `--pulse-reject` /
  `--pulse-error` percentages (default 100). `pulsestyle_onevent/ondetect`
  and `showcancelled/noshowcancelled` declarations, or `--pulse-style` and
  `--show-cancelled`, place the x of filtered and cancelled pulses (A8-D6,
  A8-D7); pulse limits do not change delay composition (A8-D9)
  ([ADV-008 fixtures](../tests/fixtures/sim/feature_completion/adv_008/readme.md)).
  V §§14.2.3–14.2.4, 14.6; SV §§30.4.3–30.4.4, 30.7 **[1995/SV-2009 restored]**.
- 🟨 **System timing checks and notifiers** — `$setup`, `$hold`,
  `$recovery`, `$removal`, `$skew`, `$period`, `$width` and `$nochange` run
  per instance on their terminals' transitions (z as x, x<->z none, any bit
  of a vector; A9-D10) with `edge[...]`/`posedge`/`negedge` control, `&&&`
  conditions (least significant bit, x enables only `==`/`!=`; A9-D8,
  A9-D9) and limits in the module's time unit (min:typ:max selected, a
  negative limit is zero; A9-D13). Windows follow 31.3-31.4 exactly (A9-D1,
  A9-D2, A9-D4, A9-D11, A9-D12); events at time 0 do not count (A9-D3);
  duplicate checks keep the larger limit with a warning (A9-D6). A violation
  is reported on stderr with the check's source, instance, time and event
  times, and moves its notifier x->0, 0->1, 1->0 (z stays) once per event
  through an ordinary variable write that sequential UDPs consume (A9-D5,
  A9-D7). `--no-timing-checks`, `--no-notifiers` and
  `--no-timing-check-messages` (and `[simulator]` keys) turn them off. The
  owned Db keeps every check with its events, limits and notifier and the
  model keeps writable limits per check for later annotation. Located errors
  reject non-scalar notifiers, a `$width` notifier without threshold and
  mixed `$period`/`$width` edge lists
  ([ADV-009 fixtures](../tests/fixtures/sim/feature_completion/adv_009/readme.md)).
  All checks of an instance form one runtime set; terminal changes mark the
  set and one hidden process per design runs every marked set.
  V §§15.1–15.7; SV §§31.1–31.8 **[1995/SV-2009 restored]**.
- ✅ **Combined and negative timing checks** (ADV-010) — `$setuphold` and
  `$recrem` run as their `$setup`/`$hold` and `$removal`/`$recovery` parts
  with every optional argument: notifier, timestamp and timecheck
  conditions (read at the delayed events, the first delayed event's with the
  timestamp condition) and explicit delayed reference and data signals
  (A10-D1). Negative limits need `--neg-timing-checks` or `[simulator]
  neg_timing_checks`; without it they count as 0 with a warning and delayed
  signals are copies, as with `--no-timing-checks` (A10-D2). With it llg
  solves the smallest delays per signal and edge class (difference
  constraints, one-unit margin inside windows of two or more units; an
  inconsistent set zeroes its most negative limit and solves again, with a
  warning; A10-D3, A10-D5), creates implicit delayed signals, settles a
  negative limit sum to 0 and keeps a sum of 0 or 1 as a check that never
  reports (both warned, A10-D4), and runs the module's checks except the
  skew checks on the delayed signals with adjusted limits, reporting the
  undelayed times (A10-D6; a limit adjusted to 0 or less is warned).
  Delayed signals are transport delays with cancellation (A10-D10).
  `$timeskew` and `$fullskew` run timer-based or event-based, with
  remain_active (A10-D9); `$nochange` accepts negative offsets with or
  without the option (A10-D7, A10-D8). Located errors reject delayed signals
  of another width, naming their own signal, two names for one signal or one
  name for two, and unknown skew flags
  ([ADV-010 fixtures](../tests/fixtures/sim/feature_completion/adv_010/readme.md)).
  V §§15.2.3, 15.2.6, 15.3.2–15.3.3, 15.5, 15.8; SV §§31.3.3, 31.3.6,
  31.4.2–31.4.3, 31.9 **[1995/SV-2009 restored]**.
- 🟨 **SDF** — `$sdf_annotate` (every argument of SV 32.9: scope, configuration
  file, log file, mtm_spec, scale_factors, scale_type) and `--sdf
  [min:|typ:|max:][<scope>=]<file>` read OVI SDF 2.1 and 3.0 files when the
  model is generated and apply them, whole or not at all (A12-D5), when the
  call executes: IOPATH (COND, CONDELSE; RETAIN ignored), PATHPULSE,
  PATHPULSEPERCENT and delval pulse limits (A12-D7), DEVICE on paths and on
  the primitives and UDPs behind cells without paths (A12-D11), PORT,
  INTERCONNECT and NETDELAY to ports and nets as interconnect stages with
  pulse limits and INTERCONNECT_MIPD (A12-D8 to A12-D10), every Table 32-2
  timing check entry with violation reports naming the new limits, and
  negative SETUPHOLD/RECREM limits that settle and re-solve the delayed
  signal delays at run time. ABSOLUTE and INCREMENT (floored at 0, A12-D12)
  values, min:typ:max selection, scale factors and types, TIMESCALE and
  per-module rounding follow 32.5-32.9; events already scheduled keep their
  times, and calls that lead an initial procedure apply before time 0
  (A12-D1). Not applied: IEEE 1497 LABEL (specparams, SV 32.4.3) and
  BIDIRECTSKEW, and separate per-source delays on multisource nets
  ([known issue](known_issues.md#sdf-reading-and-annotation-limits-adv-011-adv-012);
  [ADV-011](../tests/fixtures/sim/feature_completion/adv_011/readme.md) and
  [ADV-012 fixtures](../tests/fixtures/sim/feature_completion/adv_012/readme.md)).
  V ch.16; SV ch.32 **[1995/SV-2009 restored]**.

## 9. Functions & tasks

- 🟨 **Calls and storage** — Functions/tasks, expression returns, void functions,
  named arguments and defaults are represented. Defaults evaluate only when
  omitted and may read earlier captured formals without repeating side effects.
  Fixed integral array/struct/union inputs, locals, returns and output/inout
  copy-out retain declaration order, state and lifetime, including nested
  forwarding, named/default aggregate arguments, early returns/local disables
  and arrays beyond packed capacity (descriptor transport). Numeric and admitted
  native string/chandle signatures have separate paths. Static outputs retain
  formal storage; only inout copy-in overwrites it, while automatic outputs get
  typed defaults. Native records cross input/output/inout formals and results
  by value, including nested calls, recursion, suspension and cancellation
  (SIM-003). Resizable containers cross formals and results by value and live in
  automatic or static subroutine locals (SIM-006). Native record `ref` formals
  bind whole subroutine records and module, static and procedural-block
  records, and container `ref` formals alias whole containers (SIM-008).
  Fixed arrays of native records, of any dimension, cross input, output and
  `ref` formals and fixed arrays of strings copy in and out of calls
  (SIM-007); a row of a multidimensional one is an input, output or inout
  actual. A string-returning function called in an expression copies out its
  packed output and inout formals as other expression calls do
  ([ki_uvm_run](../tests/fixtures/sim/feature_completion/ki_uvm_run/readme.md)).
  A function with a packed, real or string result called in an expression
  copies out a packed, real or string element of a queue, dynamic or
  associative array when it returns, before the rest of the expression, and
  evaluates an input with an effect before a later inout actual is copied in
  (decision EO-D3,
  [sim_008](../tests/fixtures/sim/feature_completion/sim_008/readme.md));
  a packed, real or string element of a queue, dynamic or associative array
  nested in such an element, at any depth (`sq[0][1]`, `aq[k][2][0]`,
  `sk["a"][0]`), copies out the same way, in a call statement too: the copy-out
  locates the element when the callee returns, and an inout's copy-in when the
  call starts, each at every level (decision EO-D3).
  V §§10.2–10.3; SV §§13.3–13.5 **[1995/2001/SV-2005]**.
- 🟦 **Automatic/reentrant and finite zero-time calls** — Per-activation
  storage, finite recursion, local named-block exits, selected copy-out and
  nested const-ref forwarding are represented. Static scalar and fixed-array
  storage is per declaration and module instance, including explicit static
  locals in automatic subroutines.
  Recursion is capacity-limited as stated above. V §§10.2.3, 10.3.1;
  SV §§6.21–6.22, 13.3–13.5 **[2001/SV-2005]**.
- 🟨 **References** — `ref`/`const ref` alias matching packed variables, fixed
  integral arrays/records/unions, admitted unpacked members/elements (including
  members of unpacked-record array elements, with runtime indices bound once at
  the call), whole queue, dynamic and associative variables, and retained
  packed cells for queue, dynamic-array and associative elements
  ([sim_008](../tests/fixtures/sim/feature_completion/sim_008/readme.md)). A
  cell follows its element until §13.5.2 outdates it (removal, `new[]`,
  `delete`, whole assignment); the outdated element keeps its last value,
  shared by every reference to it. String/chandle references use native
  storage; real/shortreal references bind the actual's numeric cell (SIM-005),
  or for an element or record member a stable `double` of a retained reference
  ([sim_005](../tests/fixtures/sim/feature_completion/sim_005/readme.md)).
  Native record `ref` formals take a whole subroutine record by address, and a
  module, static or procedural-block record (or a constant member/index
  selection of one) through a specialization of the callee per bound record
  set that names the record's members directly, so writes publish and wake
  `always_comb`, `@` and `wait` readers at once. Container and fixed-array
  elements and their members bind through a retained reference, and every store
  through the formal reaches the element's readers at that store, whatever its
  form ([record_ref_write_paths](../tests/fixtures/sim/feature_completion/sim_008/readme.md)).
  A run-time record element of a module record binds through one
  specialization per element under a decision tree in statement calls, and a
  function call in an assignment, `return` or system-task statement lowers the
  statement once per element (`record_ref_element_select_expression`); a task
  that waits on the formal stops the run when the index selects no element,
  at any array size
  ([record_ref_element_select](../tests/fixtures/sim/feature_completion/sim_008/readme.md)),
  also below a constant element select (`o.m[1].a[k]`, `record_ref_element_select_nested`).
  So does a task that waits on a `ref` formal bound to an index-selected element
  of a fixed array, queue or dynamic array of records, packed structures,
  integers, reals or strings (`ref_wait_unselected_*`, decision S13-D6); a
  callee that does not wait keeps the default of the element type.
  Virtual-interface methods take these actuals through a bound dispatch entry
  ([record_ref_interface_method](../tests/fixtures/sim/feature_completion/sim_008/readme.md)),
  and a method waiting on an element-bound formal through one watching entry
  per interface instance (`record_ref_interface_element_waits`).
  Record elements with queue or dynamic-array members bind through companion
  containers the runtime mirrors, at the member's size per change
  ([record_ref_container_member](../tests/fixtures/sim/feature_completion/sim_008/readme.md)).
  Members of subroutine records with container members pass the record's own
  companions, or mirrors of nested slots at 16 or more cells
  ([record_ref_subroutine_container_member](../tests/fixtures/sim/feature_completion/sim_008/readme.md));
  a task waiting on such a formal rejects. A task waiting on a formal bound
  to an element or member of an element of a subroutine record, or of a
  queue element, wakes at every store into what it binds: the owner's,
  a sibling branch's and those through other `ref` formals (decision S09-D4,
  `record_ref_subroutine_element_wake`, `record_ref_container_member_wake`),
  also when a task forwards a member of its record `ref` formal to the waiter,
  at any depth (`record_ref_forwarded_member_wake`); fork branches use the
  owner's record whole as a call operand or copy source. A run-time index of
  a subroutine record that selects no element stops at the actual (S07-D15,
  `record_ref_subroutine_unselected`, `record_ref_forwarded_member_unselected`);
  a `ref` stop ends the run at the call, and no caller runs on
  (`S07-D15_ref_stop_nested_call`). A run-time record
  element (`o.m[1].a[k]`, `t.e[k]`) compares with `==`, `!=` and `===`, and a
  subroutine record's `t.m[1].a[k]` is an assignment source and target
  (`record_element_select_equality`). At 16 or more cells a queue, dynamic
  or associative member below an element of a subroutine record or class
  record property (`h.m.big[k].q`, `t.e[1].q`) is the element's nested slot,
  which a statement, condition, loop header or wait binds to an alias in
  place: a write is a store into the record for its waiters, record watches
  and the mirrors of `ref` formals bound to the element
  ([ki_simb_defects_11](../tests/fixtures/sim/feature_completion/ki_simb_defects_11/readme.md));
  as a timed assignment target, a returned value or a task `ref` actual it
  rejects, as does the element read whole outside an assignment without a
  blocking timing control, an equality or an immediate display or
  string-format task, which read it from a copy, as an equality reads a whole
  member array of records held in one slot, whatever the members
  (`s.big == r.big`, `h.m.big == ms.big`, `s.big == arr`,
  [ki_simb_defects_15](../tests/fixtures/sim/feature_completion/ki_simb_defects_15/readme.md);
  [known issue](known_issues.md#native-record-values-outside-by-value-subroutine-storage)).
  Such a member array moves whole, and its cells whole, to and from records,
  fixed, dynamic and queue arrays, blocking and nonblocking, and a constant
  index outside a member array of a native value reads the default and drops
  a write, as a run-time one does (SV 7.4.6)
  ([ki_simb_defects_13](../tests/fixtures/sim/feature_completion/ki_simb_defects_13/readme.md)).
  A queue, dynamic or associative member of a cell selected at run time
  below 16 cells (`s.e[i].q`, `mr.e[i].q`, `h.m.e[i].q`) is the cell's own
  array: an assignment, call, system-task or `return` statement lowers once
  per cell with the index taken when it starts, and an index selecting no
  cell reads an empty array and writes nowhere (SV 7.4.6)
  ([ki_simb_defects_13](../tests/fixtures/sim/feature_completion/ki_simb_defects_13/readme.md)).
  Run-time elements of module records below 16 cells in calls inside
  conditions and loop headers, and reference-formal NBAs remain restricted. Fixed packed scanner destinations retain checked selected
  views through ref formals. Subroutine actuals must be
  eligible variables, not function/reduction/conditional/cast/pattern temporaries;
  packed bit/part actuals rejected by the frontend are not legalized by internal
  projections. SV §13.5.2 **[SV-2005]**.
- 🟨 **Timed tasks and parallel bodies** — Admitted delay-only tasks suspend;
  event/cancellation-sensitive calls preserve values/selectors and check
  cancellation before copy-out. Synchronous joined numeric branches share
  the suspended activation. join_any/join_none branches share enclosing
  automatic packed/real variables through a reference-counted activation frame
  that lives until the declaring scope and every branch are done, so either
  side sees the other's writes (the shared loop variable reads its final
  value); fork block item declarations are created per fork execution
  ([sim_010](../tests/fixtures/sim/feature_completion/sim_010/readme.md)).
  Automatic strings and the resizable containers of subroutine storage are
  shared the same way with branches of every fork kind. Event controls and
  `wait` on automatics that a fork branch names subscribe to the shared cell,
  so another process's store wakes them, and a task's event control on its own
  locals takes the typed call path (native formals, recursion). By-value
  packed, real and string input formals and packed and real output and inout
  formals are shared like locals (outputs are copied out at return), and so
  are string outputs, native records with their companion containers (locals
  and by-value formals) and container formals, with branches of every fork
  kind and nested forks; a function's `join_none` branches read its strings
  through their captures
  ([sim_010](../tests/fixtures/sim/feature_completion/sim_010/readme.md)
  `joined_formals`, `function_branch_formals`).
  Semaphore, mailbox, chandle and class-handle variables and by-value handle
  formals (inputs, and outputs copied out at return) are shared through an
  opaque frame slot
  ([sim_016](../tests/fixtures/sim/feature_completion/sim_016/readme.md)); a
  class method's branches use its receiver, implicitly or as `this`
  ([sim_011](../tests/fixtures/sim/feature_completion/sim_011/readme.md)).
  A `ref` formal initializes fork block items (`ref_formal_fork_initializers`);
  any other reference to one inside `join_any`/`join_none` is illegal
  (SV 9.3.2) and rejects with its location. `fork ... join` branches read,
  write and wait on packed, real, string, event, class, chandle, virtual
  interface, semaphore, mailbox, `process`, queue, dynamic and associative
  `ref` formals through the caller's actual (`ref_formal_fork_join`,
  `ref_formal_fork_join_handles`, `ref_formal_fork_join_process`,
  [ki_simb_containers_boundary](../tests/fixtures/sim/feature_completion/ki_simb_containers_boundary/readme.md),
  SV 13.5.2). Static-local
  task NBAs are represented, including arrays; NBAs targeting automatic locals
  or automatic formals reject. V §§9.8.2, 10.2; SV §§9.3.2, 10.4.2, 13.3.2
  **[1995/SV-2005]**.
- 🟨 **Hierarchical calls and special formals** — Resolved module/interface/
  package/parent callees retain their owning instance, including fixed aggregate
  formals/results and per-instance static state. Input event formals are typed
  by-value event-handle parameters and output/inout/ref event formals typed
  handle addresses (an output or inout assigns its handle back at return, a
  `ref` rebinds the caller's handle at once), alongside native formals
  ([sim_009](../tests/fixtures/sim/feature_completion/sim_009/readme.md)).
  Events declared in procedural blocks and subroutine bodies are their own
  objects, a new one per automatic activation. A `ref` formal read by an
  event control binds a whole module-signal actual (or, for a native record
  formal, a module, static or block record) per specialized task copy; a
  `wait (cond)`, explicit event control or implicit `@*` on a packed or real
  `ref` formal (a select, operator, qualifier or list naming an event being
  evaluated by the waiting process, SIM-013) follows the actual through its
  descriptor in the typed body: a whole variable, a fixed-array, queue,
  dynamic or associative array element, an unpacked-structure member, a class
  property or a whole unpacked aggregate; virtual-interface `ref` formals are
  typed handles. There is no call-site expansion (SIM-009-A03), so such tasks
  recurse, run as class methods and take native formals. Waits and `@` on
  string and class-handle `ref` formals follow the change marker of the
  module, package, static, process or fork-shared variable, class property or
  array element the actual names, and a handle store through a `ref` formal
  wakes waiters at the store (decisions S09-D1..D7); branches waiting on a
  parent's automatic string or handle wake on its writes. A packed `ref`
  formal a task waits on, bound to an element of a container class property
  or a member of a record class property, wakes on direct stores: the
  property publishes on its object's marker, which the reference follows
  (`ref_wait_*` in sim_014). Native record `ref` formals waited on with
  whole class-property or task-automatic records, and column-form ones with
  element actuals holding native members, reject explicitly
  ([known issue](known_issues.md#waited-ref-formals-with-unobservable-actuals)).
  Event expressions over by-value formals copy them when the control arms;
  event formals of class methods, virtual ones included, take the typed path
  ([sim_014](../tests/fixtures/sim/feature_completion/sim_014/readme.md)).
  Process-handle formals of every direction execute (SIM-015, §12); the
  forms in [rejected process-handle forms](known_issues.md#rejected-process-handle-forms)
  reject. Timed tasks with native record formals in module, generate-scope and
  interface instances called hierarchically, and upward-referencing functions,
  execute (FIN-001 probes). V §12.4 **[1995]**.
- 🟨 **Read-only helper calls** — Event, continuous, force and other read-only
  evaluators admit bounded numeric value/const-ref helpers with private locals,
  loops, nested eligible calls and fixed integral reductions. Private
  concatenation/positional-pattern stores and compound mutations are allowed
  only when every destination is private. Stateless static formals use private
  callback copies; result independence must hold across normal/return/loop exits.
  Legal helpers that are not read-only (visible writes, persistent static state,
  descriptor-array formals) run in the waiting process for blocking event
  controls and in the evaluating process for continuous assignments, whose
  called-function writes are procedural (SV 6.5); event evaluation count is the
  owner policy of one evaluation at arm time and one per dependency change.
  Force sources, intra-assignment and NBA/`->>` event controls and named-event
  or real event lists also evaluate them in processes (RTL-007b).
  `$monitor`/`$strobe` arguments run them in Postponed only when their stores
  target the helpers' own storage, applied without publication; a visible write
  rejects (SV 4.4.2.9). Imported (DPI) functions in event expressions run in the
  waiting process; in `$monitor`/`$strobe` an import is admitted unless it is a
  context import in a design that declares DPI exports, through which it may
  write (SV 35.5.3, 4.4.2.9; [sim_013](../tests/fixtures/sim/feature_completion/sim_013/readme.md)).
  Suspension and arbitrary shared/native captures reject.
  Unique/priority diagnostics remain active; side-effect-free source alone does
  not establish eligibility.
- ❌ **Unsupported or illegal call forms** — Recursive task calls requiring
  an inline event/ref environment (an unpacked aggregate `ref` formal or an
  unpacked-member actual of a waited `ref` formal)
  remain rejected. Typed recursive delay-bearing tasks use independent
  SCC/arena activations; direct and mutual recursion have witnesses in
  [the function/task suite](../tests/sim_function.rs) and
  [sim_009](../tests/fixtures/sim/feature_completion/sim_009/readme.md).
  Jumps into other lexical scopes/backward unstructured jumps remain
  rejected; timing-bearing class tasks (SIM-011) and virtual-interface tasks
  (SIM-012) execute. Direct task calls and
  blocking `#/@/wait` inside functions are illegal; timing in an admitted detached
  join_none branch is separate. Disabling a task leaves output/inout results
  unspecified, unlike local block-disable followed by normal task return.
  V §§10.3.4, 11; SV §§9.6, 12.8, 13.4.

## 10. System tasks & functions relevant to simulation

### Output and formatting

- 🟦 **Console/file output** — `$display/$write/$strobe/$monitor`, monitor
  `$monitoron/$monitoroff` and b/o/h variants;
  `$fopen/$fclose/$fdisplay/$fwrite/$fstrobe/$fmonitor` support owned descriptors, standard streams and multichannel fan-out.
  Write omits the added newline; explicit format conversions override variant
  radix. V §§17.1, 17.2.1–17.2.2 **[1995/SV-2005]**.
- 🟨 **Typed formatting** — `%d/%h/%x/%b/%o/%c/%u/%z/%v/%t`, `%f/%e/%g`, `%s`,
  `%m`, `%l`, `%p/%0p`, `%%` and width/precision/`-`/`%0` flags share one typed
  formatter for display, file, monitor/strobe and string outputs. Unsized `%d`
  uses the maximum unsigned decimal width of the argument's width, and 11
  characters for a signed argument of 2 to 32 bits (S24-D1); `%0` the minimum,
  explicit widths are minimums; X/Z digits follow SV §21.2.1.4. Real arguments of integral
  conversions round to 64-bit integers and integral `%e/%f/%g` arguments
  convert to real. String literals in argument lists start format segments;
  empty arguments print a space. A real without a format specification prints
  in C's shortest `%g` form (`1.5`, `2`, [S24-D3](lrm_decisions.md#display-formatting-sim-024)).
  `%s` prints a zero byte of a packed vector as a space and `%0s` drops it
  (S24-D4); arguments a run-time format leaves over print in their default
  formats (S24-D5). `%m` names the enclosing named block,
  subroutine or generate block; in a class method it names the method below its
  class and the scope that declares the class (`C.f`, `p.D.g`, `tb.L.k`,
  S99-D10), followed by its named blocks (`C.f.fb`); a named `fork`-`join`
  is a named block (`tb.top`, CD-D2). `%p` prints arrays (declared order), queues,
  dynamic and associative arrays, unpacked and packed structures (named
  members), packed unions, enums (names), quoted strings, other singular
  values as unformatted display text (SV §21.2.1.7: a top-level integral
  argument in its automatic `%d` field, an element's digits alone, reals in
  C's shortest `%g` form, S24-D2), class objects (properties, cycle
  and depth-64 markers), and `null`/`chandle`/`event`/`interface`/`process`
  for other handles; output is capped at 1 MiB with a warning
  ([sim_024](../tests/fixtures/sim/feature_completion/sim_024/readme.md)).
  A whole descriptor array, or a row of one, wider than a packed value prints
  from its cells in place ([ki_simb_defects_6](../tests/fixtures/sim/feature_completion/ki_simb_defects_6/readme.md)).
  A queue slice, also of a queue nested in an element, and a call result or
  conditional operator of a queue, dynamic or associative type print from a
  temporary of their type, also into a string
  ([ki_simb_defects_9](../tests/fixtures/sim/feature_completion/ki_simb_defects_9/readme.md),
  [ki_simb_defects_11](../tests/fixtures/sim/feature_completion/ki_simb_defects_11/readme.md)).
  A non-empty array pattern may be followed by one space after its closing
  brace, as industry-standard output places it, also by the place of a fixed
  array of records or queues in the printed value and, for fixed arrays of
  integral records, by the kind of the printed value ([S24-D2](lrm_decisions.md#display-formatting-sim-024),
  [ki_simb_defects_10](../tests/fixtures/sim/feature_completion/ki_simb_defects_10/readme.md),
  [ki_simb_defects_11](../tests/fixtures/sim/feature_completion/ki_simb_defects_11/readme.md)).
  A class pattern leaves embedded covergroup instances out ([ki_uvm_run](../tests/fixtures/sim/feature_completion/ki_uvm_run/readme.md)).
  Tagged unions and semaphore/mailbox handles reject under `%p`; non-`%p`
  conversions of unpacked values or handles reject. V §17.1.1.2; SV §21.2 **[1995/SV-2005]**.
- 🟨 **Postponed output** — Strobes print once at the end of their slot, after
  Active/Inactive/NBA iteration and after the slot's monitor reports, the last
  issued first (S25-D6); `$monitor` keeps one list
  (a new call replaces it) that reports once per slot when an argument's settled
  value differs from the printed one, governed by the `$monitoron/$monitoroff`
  flag, which outlives the list. Any number of `$fmonitor` lists are
  independent, and `$fclose` cancels them per channel (also pending `$fstrobe`s);
  a closed or invalid descriptor registers nothing, and a multichannel descriptor
  keeps only its channels that are open (S25-D7). Packed,
  real, string and `%p` container/record arguments, nested expressions, function
  calls, `%m`/`%t`/`$time` work, also in static tasks and functions (module
  variables, static formals and locals, string and handle ones included). Class
  properties work through handles, chains, `this`, static and parameterized
  classes, also in class methods, where the report keeps its object: a `$monitor`
  watches the handles and properties on the path exactly and follows a rebinding,
  and a null handle on the path when the report evaluates stops the run
  (S25-D9). A call of a function or nonvirtual method is watched exactly
  through what its body reads via the call's receiver, handle formals, handle
  properties and static handles; a read no handle binds, a virtual-interface
  member or `%p` of an object makes a `$monitor` re-evaluate every slot. A
  `$monitor` of a member of an unpacked structure property or static
  subroutine record with a string, real or handle member follows the record's
  contents marker exactly. Automatic variables stay illegal (SV 13.3.2);
  `final` blocks reject; pending reports are dropped at `$finish`
  ([known issue](known_issues.md#deferred-reports-that-name-class-state-or-activation-storage)).
  Helpers may keep their own static state or take descriptor arrays; visible
  helper writes reject (§9). Hand-derived oracles:
  [sim_025](../tests/fixtures/sim/feature_completion/sim_025/readme.md); decisions
  S25-D1 to D6. V §§17.1.2–17.1.3 **[1995]**.
- 🟦 **String formatting** — `$sformat/$swrite` and radix variants write native
  strings or packed string-like destinations with normal padding/truncation.
  `$sformatf` returns an owned string. Dynamic/nested formats and arguments
  evaluate once in source order. V §17.2.3; SV §21.3.3 **[2001/SV-2005]**.

### Input and memory files

- 🟨 **Scanning/character/line input** — `$fscanf/$sscanf/$fgets/$fgetc/$ungetc`
  write every conversion of Table 21-8 (`%b %o %d %h %x %c %s %e %f %g %t %v
  %u %z %m`, `%*`, field widths, X/Z digits) into whole and selected packed
  variables, memory elements, structure members, strings, reals, task and
  function formals, class properties and the integral, string and real
  elements of queues, dynamic, fixed and associative arrays. A destination
  selector that reads an earlier destination of the call is evaluated when its
  value is stored; only converted items are written. `%t` scales by `$timeformat` into the scope unit, integer
  conversions convert into reals, `$sscanf` reads string, packed and byte-array
  sources, `$ungetc` returns 0 and invalid descriptors return EOF. Unpacked
  aggregates other than byte arrays reject; a string character and a nested
  field of a native-record member are
  [known issues](known_issues.md#file-input-destinations-not-supported-sim-026).
  Oracles: [sim_026](../tests/fixtures/sim/feature_completion/sim_026/readme.md),
  decisions S26-D1 to D15. V §17.2.4; SV §21.3.4 **[2001/SV-2005]**.
- 🟦 **Binary input** — `$fread` loads packed variables, selects, structure
  members, memories (with start/count, either declaration direction),
  elements of 2-D memories and dynamic arrays and queues of packed elements,
  first byte most significant; a short last word fills its high bytes.
  Packed reads ignore start/count; the memory argument is legal in 2001
  without admitting other whole-array uses. `%u`/`%z` read and `$fwrite`
  writes 32-bit little-endian vecval words.
  Text and binary reads mix on one stream. `$fread` from a descriptor that is
  not open ends the run with a fatal error; final procedures run (S26-D2)
  ([sim_026](../tests/fixtures/sim/feature_completion/sim_026/readme.md)).
  V §17.2.4.4; SV §21.3.4.4 **[2001/SV-2005]**.
- 🟦 **File position/status** — `$ftell/$fseek/$rewind/$fflush/$ferror/$feof`
  preserve EOF/error and invalid/closed-descriptor status; `$rewind` is also a
  function and a successful reposition clears the error status. `$ferror` writes
  its message to a string or an integral variable (S26-D25). V §§17.2.5–17.2.7;
  SV §§21.3.5–21.3.8 **[2001/SV-2005]**.
- 🟦 **Memory images** — `$readmemh/$readmemb` accept owned string paths,
  whitespace/comments, binary/hex digits, X/Z and `@` addresses.
  The memory may be module, package, hierarchical or static storage, a static
  or automatic subroutine or block local (also fork-shared), a `ref` formal, a
  structure member, a fixed-size class property (instance or static; named
  directly, through `this` or through a handle, where a null handle stops with
  the null-access error before the file is opened), a
  whole dynamic array or queue at its current size, never resized (S27-D10),
  a slice of one checked against that size (S27-D14), an element of a
  dynamic array or queue of unpacked arrays (`da[k]`, also selected further
  inside, S27-D21), or an
  associative array with an integral index (S27-D15/D16: entries created or
  updated at each address, addresses cast to the index type, index 0 by
  default; a wildcard index is rejected, S27-D18). One element of an
  associative array of unpacked arrays (`aa[k]`, also selected further
  inside) is a fixed unpacked array that a load creates when missing
  (S27-D23); a string or wildcard index is rejected with its location. The
  whole dynamic, queue or associative array of unpacked arrays, or a slice
  of its elements, is rejected with its location (S27-D22). The memory_name is
  evaluated once per call; whole variables and locals, and constant members
  of them, load in place (S27-D13).
  Fixed packed memories may have multiple unpacked dimensions and selected
  rows/slices; runtime view selectors are captured once. A slice position may
  be variable (`[i +: w]`, `[i -: w]`, SV §7.4.6) and queue slice bounds may be
  any expressions with `$` as the last index (SV §7.10.1); each is evaluated
  once when the task runs, and a slice outside the array, with an X/Z position
  or with reversed queue bounds is an error that changes nothing (S27-D19,
  S27-D20). Remaining dimensions
  walk low-to-high in row-major order; one-dimensional 2001 omitted ranges
  instead follow declaration direction. 2009 defaults, including start-only
  calls, are low-to-high; explicit ranges retain requested direction.
  `@` addresses the highest remaining dimension. A word whose address is
  outside the memory ends the load and keeps the earlier writes, also past the
  highest address and for a start or finish argument outside the memory; words
  past a range finish that still have cells are skipped with a warning
  (S27-D7, S27-D8). Invalid later jumps stop while retaining earlier writes.
  The admitted signed `@` extension converts checked hexadecimal magnitude to
  a signed index after sign application; zero padding of the token does not
  change the selected cell. Magnitudes outside signed 64-bit index range and
  jumps outside a selected view diagnose before another write.
  Incomplete rows leave unread subwords unchanged.
  Words are unsized unsigned numbers: a leading X/Z pads with that state, known
  digits zero-extend, and a number with a digit more than the word holds is an
  error that ends the load (S27-D2); two-state words read X/Z
  as 0 (S27-D3). Diagnostics print as `WARNING: [SIM-013] memory file ...` (missing
  file, word-count mismatch, X/Z conversion, empty resizable array) or
  `llg: error: memory file ...` (malformed or too long token, address outside
  the task range or the memory, invalid range); neither changes the exit status
  (S27-D5..D9). Erroneous files never write outside the selected memory.
  **Scheduling (S27-D1):** each word is stored when the task reaches it; a
  changed word wakes its waiters once in the same time slot, an unchanged word
  is no event, and woken readers may run in any permitted order (SV §4.7). The
  [sim_027 suite](../tests/fixtures/sim/feature_completion/sim_027/readme.md)
  accepts every permitted order rather than one transcript.
  V §17.2.8; SV §21.4 **[1995/SV-2005]**.

  An enum element takes any word, member or not, truncated to the base width
  like any other packed word; a word with more digits than the element needs
  diagnoses and stops without undoing earlier writes (S27-D2, S27-D4,
  industry-standard behaviour, characterized by the `q02_enum_*` fixtures in
  `sim_undefined_behavior`). Sparse addressed 2009 files omit the no-address
  short-file warning; 2001 count warnings remain, including excess data from
  repeated in-range addresses.
  Multidimensional class properties of packed words (instance or static) are
  memories whole, by row and by slice, through a handle or `this.`.
  Real/non-packed words and fully indexed scalar targets are outside the
  memory-load argument contract; string-key associative memories are prohibited.
- 🟦 **Memory writers** — `$writememh/$writememb` emit consumable four-state words
  from the same storage forms and views in low-to-high row-major order without
  `@` addresses (S27-D11); a range outside the memory is rejected before the
  file is opened (S27-D12). Associative arrays dump their existing entries in
  index order, each word after its own `@` address with the digits of the
  index width (S27-D17); one element of an
  associative array of unpacked arrays writes its cells without addresses and a
  missing or unknown key warns and dumps the array's default value without
  creating the element (S27-D24, S27-D25).
  The same element/view restrictions apply; writers
  reject in 2001 mode. SV §21.5 **[SV-2005]**.

- 🟦 **String-sourced memory loading** — `$sreadmemb/$sreadmemh (memory,
  start_address, finish_address, string {, string})` are built-in tasks, with no
  VPI registration or file involved. The strings are one memory image (joined by
  one newline each, S26-D16) read by the `$readmem*` parser, so values, `@`
  addresses, comments, X/Z, word extension and truncation, two-state and enum
  rules and the word-count warnings are those of memory files; start and finish
  are required and load descending when start is larger (S26-D18). Any storage
  form and view `$readmemh` accepts is a legal memory, in Verilog-2001 (with its
  limits: no slices or multidimensional views) and SystemVerilog-2009. Stores
  go through the same store path as `$readmem*`, so changed words wake waiters,
  update continuous assignments and fire VPI value-change callbacks exactly
  alike. An address outside the start/finish range or the memory and a token
  that is not a number are errors that end the load (S26-D19); a `//` comment
  ends with its string and an open `/*` continues in the next (S26-D20).
  Diagnostics print as `WARNING: [SIM-013] memory string `$sreadmemh at tb:<line>:<col>`: ...`
  or `llg: error: memory string ...`. A data argument may be any string
  expression (variable, parameter, concatenation) or an integral value holding
  text, read when the task runs (S26-D17); literal-only data is compiled into
  the model.
  A wrong argument order, count or type is a located compile error. A VPI
  registration of either name while the design calls it stops the run at
  startup (S99-D6). Optional informative service (V Annex C.13; SV Annex D.14).
  The [ADV-026 suite](../tests/fixtures/sim/feature_completion/adv_026/readme.md)
  compares every load with the file image of the same text.

### Time, control and utility services

- 🟦 **Time reporting** — `$time` rounds to the unit of the scope containing
  the call (exact halves upward); `$stime` then returns its low 32 bits;
  `$realtime` retains fractions. That scope is the module, interface or program
  instance, package, `$unit` or class-declaring scope, never the caller of a
  subroutine; package and `$unit` code also contributes its precision to the
  design tick. `$printtimescale` prints `Time scale of (name) is unit /
  precision` for the named module, interface or program instance (including
  instance-array elements) or `$unit`, and without an operand for the
  module, package or `$unit` containing the call. A `$root` operand is
  rejected. `$timeformat` accepts the documented zero-or-four-argument syntax
  (V §17.3.2, Syntax 17-10; SV §20.4.2, Syntax 20-4); arguments are evaluated
  when the call runs, the suffix is copied, the zero-argument form restores the
  Table 20-3 defaults, and out-of-range units fail at run time. Intermediate
  arities are an extension, not a required missing feature, and stay
  rejected. `%t` converts integral values exactly (beyond 64 bits) and real
  values in double precision; formatting never moves scheduled events.
  Interactive delay units are not modeled (no interactive mode). See the
  [SIM-002 fixtures](../tests/fixtures/sim/feature_completion/sim_002/readme.md).
  V §§17.3, 17.7; SV §§20.3–20.4 **[1995/SV-2009]**.
- 🟦 **Finish and severity** — `$finish` is nonreturning with default diagnostic
  level 1; `$fatal/$error/$warning/$info` format messages once in source order
  with source/scope context. Fatal terminates through the final-block handoff;
  nonfatal levels continue. Finish/fatal numbers must be constant integral
  0/1/2, not OS exit codes; level 2 includes severity statistics. A run in
  which a `$fatal` executed exits with status 1, as does one ended by a run-time
  error; `$error`, `$warning`, failing assertions and `$finish` leave the
  status 0 ([exit statuses](../readme.md#using-llg), decision ES-D1).
  Outside procedures the tasks run at elaboration, once per call left after
  generate expansion, and name the scope of the call; `$error` and `$fatal`
  stop before generation (exit 1), `$warning` (an error under `-Werror`) and
  `$info` do not
  ([fixtures](../tests/fixtures/sim/feature_completion/ki_elab_tasks/readme.md)).
  V §17.4.1; SV §§20.2, 20.9–20.10 **[1995/SV-2005]**.
- 🟨 **Stop/resume** — `$stop` preserves pending work, activations, output and
  time. `--stop-policy resume` is the noninteractive default; `exit` returns
  control without finals or future-work draining. Stop numbers use the same
  constant 0/1/2 diagnostic levels. A `$stop` executed during static
  initialization is reported there and acted on when the scheduler starts,
  before any process runs. A full interactive debugger is not provided.
  V §17.4.2 **[1995]**.
- 🟦 **Conversions** — `$rtoi` truncates toward zero; `$itor` handles numeric
  signed/unsigned conversion. `$realtobits/$bitstoreal` and
  `$shortrealtobits/$bitstoshortreal` reinterpret IEEE-754 at 64/32 bits; reverse
  conversions require that width and zero X/Z positions. Shortreal rounding is
  retained. V §17.8; SV §20.5 **[1995/2001/SV-2005]**.
- 🟨 **Data/array queries** — `$typename/$isunbounded/$bits`,
  `$left/$right/$low/$high/$increment/$size/$dimensions/$unpacked_dimensions`
  use represented packed, fixed-array, dynamic/queue, associative-integral and
  string metadata. `$typename` resolves typedefs and type
  parameters at every level and names a structure, union or enumeration by its
  innermost typedef and a class by its scope
  ([TN-D1, TN-D2](lrm_decisions.md#type-names-small-decisions)). Fixed queries cover selected rows, declared formal bounds and
  descriptor-backed arrays; an out-of-range or unknown dimension yields X.
  `$size/$left/$right/$low/$high/$increment` of a nested dynamic or queue
  element (`qq[i]`) read its runtime size
  ([sim_019](../tests/fixtures/sim/feature_completion/sim_019/readme.md));
  so do queries of a nested associative element (`$size(aa["k"])`),
  and a dimension argument beyond the first dynamically sized dimension is a
  frontend error. Associative
  dimension bounds require integral index types; string/wildcard bounds are
  prohibited by SV §20.7. SV §§20.6–20.7 **[SV-2005]**.
- 🟦 **Bit and math helpers** — `$onehot/$onehot0/$countones/$isunknown` use
  packed X/Z-aware values and reject reals. `$clog2` and all 21 real functions
  mapped by SV Table 20-4 support admitted constant/runtime values, numeric
  coercion and C math-domain behavior. SV §§20.6, 20.8 **[SV-2005]**;
  `$clog2` first appeared in **[1364-2005]**.
- 🟨 **Random facilities** — Legacy `$random` and
  `$dist_uniform`, `$dist_normal`, `$dist_exponential`, `$dist_poisson`,
  `$dist_chi_square`, `$dist_t` and `$dist_erlang` match independent Annex N
  reference vectors, including invalid parameters (result 0, seed unchanged);
  seeds are written back through formals, elements, class properties,
  unpacked-structure members and variables of any width, and also in `void'(...)` statements. Every thread
  owns a stream: a static process is seeded from its instance's
  initialization stream, a forked child from its parent, so processes added to
  another instance or later in the same instance leave existing streams
  unchanged in both optimizer modes. Class objects own a stream seeded with
  the creating thread's next value (a shallow copy copies it);
  `srandom`/`get_randstate`/`set_randstate` act on threads, process handles
  and objects, and a saved state replays the next values. `shuffle` draws from
  the calling thread. 2-state seed and range arguments read X/Z as 0 and round
  reals
  ([sim_028](../tests/fixtures/sim/feature_completion/sim_028/readme.md),
  decisions S28-D1 to S28-D9 in [lrm_decisions](lrm_decisions.md)). A
  draw in a static initializer takes the next value of its instance's or
  package's initialization stream, like an object a static initializer
  creates (T1-D3); static process seeds keep a separate state of that stream.
  `randcase` (SV §18.16) selects one branch by weight: the weights are
  self-determined unsigned values evaluated once each in source order, added
  without wrapping, and one value of the calling thread's stream (the value
  `$urandom_range(sum - 1, 0)` would return) picks the first branch whose
  running total exceeds it. A zero-weight branch never runs; all-zero weights
  run nothing and warn on stderr; a negative signed weight is an error that
  ends the run at once, without final procedures (S31-D4); X/Z weight bits
  read as 0. The chosen body is an
  ordinary statement (waits, forks, timed task calls, `return`, `disable`,
  `break`/`continue`), and a weight sum that needs the 1048576 bits of the packed limit is a
  source-addressed lowering error
  ([sim_031](../tests/fixtures/sim/feature_completion/sim_031/readme.md),
  decisions S31-D1 to S31-D7 in [lrm_decisions](lrm_decisions.md)).
  Constrained and structured randomization are separate rows.
  V §17.9; SV ch.18 **[1995/SV-2005]**.
- 🟨 **Stochastic queues** — `$q_initialize/$q_add/$q_remove/$q_full/$q_exam`
  support ID-indexed FIFO/LIFO state, job/information IDs, status codes,
  precision-tick arrivals and six statistics. Outputs must be whole packed
  integer variables. Pinned by
  [adv_032](../tests/fixtures/sim/feature_completion/adv_032/readme.md)
  `queue_supported`. V §17.6; SV §20.16 **[1995]**.
- 🚫 **Stochastic queue output forms** — A selected, array-element or net
  output argument stops the run with `unsupported: `$q_add` status output that
  is not a whole packed integer variable (stochastic queue form) is not
  supported by llg` (a real argument is already a Slang type error). V §17.6;
  SV §20.16 **[1995]**.
- 🚫 **PLA tasks** — All sixteen synchronous/asynchronous AND/NAND/OR/NOR
  array/plane forms (such as `$async$and$array`) are unsupported by design.
  A call stops the run with `unsupported: system task `$async$and$array`
  (legacy PLA tasks) is not supported by llg`; it never executes as a no-op.
  V §17.5; SV §20.17 **[1995]**.
- 🟦 **Plusargs** — Arguments after `--` reach `$test$plusargs/$value$plusargs`.
  Leading-`+` prefix matching, first repeated match, literal `%%`,
  `%d/%h/%x/%o/%b/%f/%e/%g/%s`, wide four-state values and unchanged destinations
  on failure are represented, including packed container-element
  destinations. An empty string matches nothing (S26-D24); conversions of
  another kind than the variable: S26-D26. V §17.10; SV §21.6 **[1995/SV-2005]**.
- 🟦 **Host commands** — `$system` evaluates one optional string once and
  requires generated-process `LLG_ALLOW_SYSTEM=1` (also `true/yes/on`). Denial
  diagnoses, returns signed 32-bit -1 and fails without shell execution.
  Omitted commands call `system(NULL)`, distinct from empty strings; enabled
  calls return raw host status. Embedded NUL rejects; shell/status behavior is
  platform-specific. SV §20.18 **[SV-2009]**.

- 🚫 **Driver, pattern, scale and scope inspection** — `$countdrivers`,
  `$getpattern`, `$scale` and `$scope/$showscopes/$showvars` are unsupported by
  design and stop the run with `unsupported: system task `$scope` (legacy
  driver and scope inspection tasks) is not supported by llg`. V Annex C; SV
  Annex D **[1995]**.
- ❌ **Unimplemented legacy system services** — No built-in paths exist
  for `$list/$input/$key/$nokey/$log/$nolog`, or
  `$save/$incsave/$restart/$reset/$reset_count/$reset_value`. Their presence in
  the [edition allowlist](../src/core/compile/editions.rs) is not implementation
  evidence. A call reaches generic VPI dispatch, so a registered VPI
  application provides it (SV §36.3.2); without one the
  [runtime bridge](../src/sim/rt/llg_vpi.c) stops the run at startup with
  `VPI error: no VPI registration for `$reset_count``, located at the call
  (`<file>:<line>`), never a no-op. A `string`-typed formal (such as `$input`'s
  file name) is rejected at compile time instead, naming the argument's
  position. Pinned, with
  [`builtin_inventory.tsv`](../tests/fixtures/sim/feature_completion/sim_099/builtin_inventory.tsv)
  classifying every built-in no fixture calls, by
  [sim_099](../tests/fixtures/sim/feature_completion/sim_099/readme.md). This
  is distinct from the implemented numeric conversions, file I/O, `$stop`
  policy and VPI API.

### Waveforms

- 🟨 **VCD/FST** — dumping runs only on request (decision S47-D16):
  `llg --wave-tasks` (`waveform.tasks`) runs the design's `$dump*` tasks and
  `--wave <file>` (`waveform.file`) dumps the whole design with them; by
  default the tasks do nothing, the model is built without waveform support
  and the first such task prints one `SIM-024` note. `$dumpfile` names the
  file (`.fst` selects FST, any other
  name VCD; default `dump.vcd`); `$dumpvars` calls of one time step combine
  their depth, scope and variable selections, and the dump starts at the end
  of that step. Each changed variable is recorded at most once per time step
  with its end-of-step value, and not at all when that value equals its last
  record (a value restored within the step), in registration order, so
  lowering's merge of overridden nonblocking updates leaves the file
  unchanged. `--wave-deltas` (`waveform.deltas`) instead records every change
  in execution order, several per step, which makes dumps larger and slower;
  it is compiled in, so other models pay nothing for it. Packed values, array elements with declared bounds, real
  values, X/Z, aliases (one identifier code per merged net), hierarchy with
  `g[i]` loop generate scopes and femtosecond timestamps are represented, and
  so are the static variables of blocks, tasks and functions (their scopes,
  named `unnamed$$_N` for unnamed blocks, with type `begin`, `fork`, `task` or
  `function`) and named events (`$var event`, one change per triggering time
  step); `$dumpfile` takes a literal or computed name. Strings, handles,
  dynamic containers, event arrays, block-level unpacked arrays and automatic
  variables are not dumped and naming one in `$dumpvars` is an error. A block,
  task or function may name a `$dumpvars` scope, the depth counting from it.
  `$dumpon/$dumpoff/$dumplimit`, `$dumpall` snapshots and synchronous
  `$dumpflush` follow the dump state; the `$dumpon`, `$dumpoff` and
  `$dumpall` checkpoints are written at the end of their time step, after its
  records and with its final values, also with `--wave-deltas` (S47-D5); an
  output error is reported, stops the
  dump and fails the run (decisions S47-D1..D16; [SIM-047
  fixtures](../tests/fixtures/sim/feature_completion/sim_047/readme.md), read
  by an independent VCD reader and GTKWave's FST reader). Remaining gaps are
  listed in [known issues](known_issues.md#waveform-dump-coverage-limits-sim-047).
  V ch.18 **[1995/2001]**.
- 🚫 **Extended VCD port dumping** — `$dumpports` and `$dumpportsoff/on/all/
  limit/flush` are unsupported by design and stop the run with `unsupported:
  system task `$dumpports` (extended VCD port dumping) is not supported by
  llg`. V §18.3–18.4; SV §21.7.3–21.7.4 **[1995/2001]**.

## 11. Compiler directives affecting simulation

- 🟦 **Macros, includes and conditional compilation** — 2001 parameter macros,
  `define`/`undef`, `ifdef`/`ifndef`/`elsif`/`else`, generated ranges and
  caller-ordered admitted includes affect executable values in separate and
  merged units. 2009 adds token paste and stringification to construct names
  and strings; the strict 2001 profile rejects those later operators, predefined
  `__FILE__`/`__LINE__`, `undefineall`, `pragma` and keyword directives.
  Literal and bounded object/function-like macro-expanded include names resolve
  within admitted source/include roots. Missing, dynamic and unauthorized paths
  fail admission. V §§19.3–19.5; SV §§22.4–22.6,
  22.11, 22.13–22.14 **[2001/SV-2009]**.
- 🟦 **`` `timescale ``** — Resolved module, package, `$unit` and class
  declaration inheritance scales delays and time reporting; local `timeunit/timeprecision` and rounding are covered in
  §§1 and 6. Elements without a time scale take 1ns/1ps or the
  `--timescale`/`compile.timescale` value, which delays, time reporting,
  `$timeformat` defaults, VPI time properties and waveform headers follow;
  the `missing-timescale` lint warning reports the built-in default (F2-D3);
  a design in which only some elements have a time scale is an error unless
  a default is given (F2-D4). V §19.8; SV §§3.14.2.3, 22.7 **[1995/SV-2009]**.
- 🟦 **`` `default_nettype `` / `` `resetall ``** — Control implicit-net admission
  and reset later directive state; `none` rejects undeclared nets, `wire`
  restores them, and separate/merged units retain their specified boundaries.
  V §§19.2, 19.6 **[1995]**.
- 🟦 **Cell tags and pragmas** — `` `celldefine `` / `` `endcelldefine `` and
  `` `pragma `` are frontend-consumed; no dedicated simulator effects are claimed.
  `vectored/scalared` and standard attributes are accepted as simulation-neutral
  metadata, with packed values unchanged. V §§2.8, 3.3.2, 19.1;
  SV §22.11 **[1995/SV-2009]**.
- 🚫 **Charge and delay-mode directives** — `` `default_decay_time``,
  `` `default_trireg_strength``, `` `delay_mode_distributed``,
  `` `delay_mode_path``, `` `delay_mode_unit`` and `` `delay_mode_zero`` are
  optional compatibility directives that `llg` does not honor. Each active
  occurrence stops the run with `unsupported: directive `` `delay_mode_path``
  (charge and delay-mode directives) is not supported by llg` instead of being
  accepted and ignored; one inside an inactive `` `ifdef`` branch is not
  reported. V Annex D; SV Annex E **[1995]**.
- 🚫 **Protected source envelopes** — Encrypted (protected) source is
  unsupported (user decision 2026-10-27): `llg` has no decryption keys and
  does not decrypt. Every envelope in the compiled sources, active or nested,
  inside a module body, around whole modules or after a plaintext header,
  stops the run before elaboration output with one line at its opening
  directive: `unsupported: protected envelope `` `pragma protect
  begin_protected`` (protected source envelopes) is not supported by llg`;
  the Verilog-XL `` `protected`` form reads `` `protected``, a missing closing
  directive adds `unterminated`, and encryption envelopes (`` `pragma protect
  begin``/`end`, `` `protect``/`` `endprotect``), whose protection settings
  `llg` would not honor, read `encryption envelope`. The encoded text is never
  skipped silently. Protect keywords outside any envelope stay pragmas without
  simulation effect. `llg_ls` instead indexes such files with the protected
  text as a black box ([LSP protected source](config.md#lsp-protected-source)). SV §34
  ([ADV-030](../tests/sim_feature_completion/adv_030.rs)) **[1364-2005/SV-2009]**.
- 🟨 **`` `unconnected_drive `` / `` `nounconnected_drive ``** — An omitted
  input net formal, including a net-array formal, receives a pull0/pull1
  contribution that competes with the formal's internal drivers and net type
  (tri0/tri1, wired and supply nets); variable formals receive the value without
  strength. Includes, `` `resetall ``, generated and arrayed instances and
  separate/merged compilation units are covered. Resizable (dynamic) formals
  remain outside the qualified boundary. V §19.9; SV §22.9 **[1995]**.
- 🟦 **Source mapping** — `` `line ``, `` `__FILE__ `` and `` `__LINE__ `` expose
  mapped values in 2009 through nested includes, include restoration, macro
  use sites and both compilation-unit modes; a directive maps only its own
  file. 2001 admits `` `line `` without the later predefined macros. The owned
  Db keeps each node's physical position and a separate per-file `` `line ``
  map. Every file-based location keeps the physical `path:line:col` first and
  appends `` (`line file:line) ``: Slang, strict-edition and lint diagnostics
  (CLI text, `--lint-json` `logical_file`/`logical_line`), simulator
  diagnostics, assertion messages and coroutine site locations. The language
  server keeps physical ranges and adds the mapped origin as related
  information ([RTL-106](../tests/sim_feature_completion/rtl_106.rs)).
  Scope-based runtime locations (`$finish`, severity tasks) print a scope path
  and stay physical. Physical `` `__FILE__ `` is the path the file was opened
  by: the source path as given, or the include directory as given joined with
  the `` `include `` name (a local include joins the including file's
  directory); diagnostics keep canonical paths. A macro reports the file it is
  expanded in.
  V §19.7; SV §§22.12–22.13 **[2001/SV-2009]**.
- 🟦 **Keyword/macro state** — `` `begin_keywords `` / `` `end_keywords `` retain
  lexical tables without changing the edition; `` `undefineall `` clears macros.
  SV §§22.5.3, 22.14 **[SV-2005/SV-2009]**; keyword directives first appeared in
  **[1364-2005]**.

## 12. Verification and foreign interfaces

These are bounded implementations, not full verification-infrastructure support.

- 🟨 **Classes** — Nominal construction, constructor chaining, inherited/static/
  virtual/super dispatch, parameterized layouts and forward/const/access
  metadata are represented. Timing-bearing tasks are stackless coroutines:
  virtual, `super`, static and hierarchical task calls suspend, return through
  output and `ref` formals, keep independent automatic locals per activation,
  and virtual dispatch to a suspending override enters it with the receiver
  fixed at the call, so rebinding the handle during a wait changes only later
  calls. A virtual override that changes the method's visibility (`local`,
  `protected` or public) warns and still overrides; each call keeps the
  visibility of the method its handle's class declares, and `-Werror` makes
  the override an error
  ([S08-D1](lrm_decisions.md#override-visibility-u2)). Packed, unpacked-record
  (integral leaves; member, bit and part
  selections), real, string, chandle and class-handle properties have explicit
  storage, and records with string, real or handle members are one value per
  object; resizable-container and one-dimensional fixed-array properties are
  per-object containers with per-object initializers. Properties are reached
  through `this`, handle variables, subroutine handle locals and formals, and
  handle-property chains (`n.next.val`). A shallow copy `new h` or `new this`
  (SV 8.11) allocates the source expression's class type without running
  constructors or initializers and copies every property and the random
  stream; handle properties keep naming the same objects. Every object owns
  a random stream seeded from its creating thread; the built-in
  `srandom`/`get_randstate`/`set_randstate` act on it, through any handle or
  `this`
  ([sim_028](../tests/fixtures/sim/feature_completion/sim_028/readme.md)).
  A null receiver, property access or copy
  source is a run-time error at its source position that ends the run before
  the rest of the statement runs; the final procedures still run (S99-D8,
  S99-D11)
  ([sim_011](../tests/fixtures/sim/feature_completion/sim_011/readme.md)).
  Methods hold named `begin`-`end` and `fork`-`join` blocks with automatic
  and static locals; a `disable` of such a block or of a class task, from the
  method or from another process, ends every active execution in every
  object (CD-D1). Value parameters, localparams and type parameters read in
  method bodies, nested classes and out-of-block (`extern`) bodies take each
  specialization's own values
  ([ki_class_defects](../tests/fixtures/sim/feature_completion/ki_class_defects/readme.md)).
  Unreachable objects, including cycles through handle, container and record
  properties, are reclaimed at scheduler safe points (after a process turn or
  region callback) once enough objects were allocated; objects reachable from
  module and static storage, suspended processes and their fork branches,
  method receivers, mailbox messages and pending deliveries, queued
  nonblocking updates and waits stay alive, and reclamation never changes
  handle identity or random streams (SV 8.27,
  [sim_018](../tests/fixtures/sim/feature_completion/sim_018/readme.md)).
  `LLG_GC_THRESHOLD`, `LLG_GC_GROWTH_PERCENT`, `LLG_GC=0` and `LLG_GC_STATS=1`
  tune, disable or report collection; limits are listed under
  [collector limits](known_issues.md#collected-objects-keep-some-runtime-objects-and-defer-collection).
  Static record properties of any record type are one shared record, stored
  like a package record ([sim_011](../tests/fixtures/sim/feature_completion/sim_011/readme.md)).
  Rows of multidimensional class properties of packed cells read into and
  write from array variables, rows, patterns and resizable arrays and print
  with `%p`; a whole one takes an array variable; a member of a packed element
  of a class array property is written by an assignment statement; bit and
  part selects of one of its elements read and write
  ([ki_simb_defects_7](../tests/fixtures/sim/feature_completion/ki_simb_defects_7/readme.md)).
  Instance record properties with container members, a row of a
  multidimensional property as a fixed-array formal's actual or in an
  equality, and multidimensional properties of
  non-packed elements,
  container
  properties selected through other handle expressions or outside procedural
  statements remain restricted; constrained randomization has its own row.
  SV ch.8 **[SV-2005]**.
- 🟨 **Virtual interfaces** — Typed instance/modport identity survives rebinding,
  class/formal storage, record members, fixed arrays (any range) and dynamic,
  queue and associative storage, function results and class type parameters
  (a configuration database's `T read()` and `inout T` copy-out;
  [ki_uvm_run](../tests/fixtures/sim/feature_completion/ki_uvm_run/readme.md)). Packed member access (also through class
  properties and record members), methods, null/type checks and clocking-input
  samples are present. Timed tasks dispatch through any receiver storage and
  stay on the instance named at the call while the variable is rebound; event
  formals of every direction keep their identity; a method call or member
  access through a null handle is a fatal run-time error at its source
  position that ends the run before the rest of the statement runs, without
  the final procedures (S99-D8)
  ([sim_012](../tests/fixtures/sim/feature_completion/sim_012/readme.md)).
  An array of interface instances, an interface-array port or a slice of one
  assigns and passes as an array of handles, leftmost element first (one
  dimension; [known issue](known_issues.md#arrays-of-interface-instances-of-several-dimensions-as-values)).
  Named events of the bound instance and elements of its event arrays trigger,
  wait, read `.triggered` and are assigned through a handle
  ([virtual_interfaces](../tests/fixtures/sim/virtual_interfaces/readme.md),
  [known issue](known_issues.md#event-forms-through-virtual-interfaces)).
  Synchronous drives through handles, views, class properties and array
  elements (output, skewed, cycle-delayed, selected and inout-net drives) go
  to the instance the handle names when the drive executes; rebinding never
  redirects a pending drive
  ([sim_034](../tests/fixtures/sim/feature_completion/sim_034/readme.md)).
  Blocking and nonblocking (untimed, `#d` and event-controlled) procedural
  writes of whole members and of bit, part and indexed part selects through
  a handle (class property or automatic task formal) wake exactly the
  waiters, continuous assignments and VPI value-change callbacks whose value
  changed, and a view's input member stays read-only for selects
  ([sim_099](../tests/fixtures/sim/feature_completion/sim_099/readme.md)).
  A member that an instance's output port also drives (illegal by SV
  §23.3.3.2, but run, as a verification library's bus example needs) keeps
  the port's continuous assignment when a handle writes it: the write holds
  until the port's formal changes value (decision A21-D3,
  [ki_uvm_run](../tests/fixtures/sim/feature_completion/ki_uvm_run/readme.md)).
  A write through a handle to a variable declared as an input port of the
  interface is a located compile error (SV §23.3.3.2, decision A21-D7,
  [ki_illegal_port_writes](../tests/fixtures/sim/feature_completion/ki_illegal_port_writes/readme.md)).
  Unpacked members (fixed arrays of any element type, also of reals,
  strings and records, queues, dynamic and associative arrays) are used
  through a handle wherever the member named through the instance can be:
  values, targets, slices, rows, elements and their selects, updates,
  container methods, actual arguments of every direction, equality,
  `inside`, `foreach`, streams, patterns, concatenation items, reports,
  waits and implicit sensitivity, and blocking, nonblocking, delayed and
  event-controlled writes. A use names the instance the handle binds where
  it is evaluated (decision VM-D1); a nonblocking write locates its target
  at issue (VM-D2), a timed blocking one after its control
  ([virtual_interfaces](../tests/fixtures/sim/virtual_interfaces/readme.md)).
  Through a handle of an interface type the design never instantiates,
  which is always null, an unpacked member compiles and its first use ends
  the run, as a null handle's does.
  Handles held by class objects whose virtual methods use them, sent through
  `mailbox #(virtual ifc)`, passed to timed tasks and captured by fork
  branches execute. Modport expression ports and an interface instance used
  directly as a value outside virtual-interface assignments (a mailbox
  message) reject
  ([known issue](known_issues.md#modport-expression-ports-through-virtual-interfaces)).
  Interface instances declared in an interface, at any depth and as elements
  of instance arrays, are selected through a handle (`v.tx`, `v.a.l`,
  `v.ls[1]`) as values (assignments, also to a modport view, actual
  arguments, comparisons), and member reads, writes, waits and method calls
  go through the whole path (`v.tx.x`, `v.a.l.f()`) to the nested instance of
  the instance bound when the access executes; a null handle is the same
  fatal run-time error. A member of a generate block inside an interface
  through a handle (`v.g.x`) is a located error
  ([virtual interfaces](../tests/sim_virtual_interfaces.rs)).
  SV §§25.5, 25.7, 25.9–25.10 **[SV-2009]**.
- 🟨 **Programs** — Named, nested (implicitly instantiated) and bound
  programs with module-style, interface and modport ports, package imports,
  classes, generate constructs and hierarchical references between programs;
  anonymous programs in packages and `$unit` declare programwide subroutines
  and classes. Initials and continuous assignments run in Reactive; `#0`/NBA
  stay in the reactive set (Re-Inactive/Re-NBA), and a module task keeps the
  region set and program origin of the thread that calls it. `$exit` ends
  every initial and descendant of its originating program (including
  detached children forked by called module tasks) and is ignored outside
  one. A program's last initial ending cancels its descendants; all program
  initials ending calls `$finish` at once, without running the slot's pending
  events (decision S32-D1). Always procedures, primitives and module,
  interface or program instances in a program, and design references to
  program items, are frontend errors
  ([sim_032](../tests/fixtures/sim/feature_completion/sim_032/readme.md)).
  With `--top`, an uninstantiated top-level program is elaborated only if it
  is named. SV §§24.3-24.7 **[SV-2005]**.
- 🟨 **Clocking** — Declarations, aliases, default/global clocks (also named
  by `default clocking cb;`, and nested per module), concrete interfaces,
  modport clocking ports, virtual-interface handles and views, and events
  support input `#1step`, `#0` and constant positive-skew samples on irregular
  clock intervals. Inputs may be bound to signals, selects, concatenations,
  hierarchical and member expressions and computed or function-call
  expressions of packed, real or shortreal type, or of unpacked fixed-size
  type (fixed arrays and unpacked structures with integral leaves, in both
  record storage forms), which sample their whole value; `@(cb.x)` and
  edges on clockvars see sampled-value changes. An edge input skew
  (`input negedge x` under `@(posedge clk)`, `@(negedge clk)` or `@(clk)`)
  samples as `#1step` at each such edge of the clock signal and holds that
  sample from the edge on (decision K1-D2)
  ([sim_033](../tests/fixtures/sim/feature_completion/sim_033/readme.md)).
  Synchronous drives capture their value (and `##n` count) when they execute
  and commit in Re-NBA after the constant output skew; off-event drives act at
  the next event, `##n` drives mature `n` events of the target block later
  without blocking, and drives maturing together commit in issue order. An
  output or inout on a net drives it through its own strong driver that starts
  at `'z` and resolves with the net's other drivers. Design processes woken by
  the Observed clocking event run before the reactive set of the same pass.
  Drives go through concrete blocks, modport clocking ports and virtual
  interfaces (decisions S34-D1-D4,
  [sim_034](../tests/fixtures/sim/feature_completion/sim_034/readme.md)).
  Admitted signal-edge qualifiers and selected targets (element selects, then
  a part-select) are present. An output or inout bound to an expression over
  wired nets (selects, concatenations with variables, bits that port
  connections merge, `wand` and `tri0` nets) drives only the bits the
  expression names, through a clocking driver of its own on each net; a
  concatenation drives each part. Selects of a clockvar bound to an expression,
  directly or through a virtual interface, drive those bits of the expression;
  a clockvar bound to a part-select keeps its range (decision K2-D1). A
  runtime select of a clockvar bound to a concatenation rejects explicitly.
  String, class handle, event, unpacked or
  tagged union, queue, dynamic and associative array inputs (and unpacked
  inputs with such a member) reject (decision K1-D1); unpacked inputs with a
  real leaf, `edge` skews and edge skews with a delay or under an event list
  reject explicitly. `@(vif.cb)` waits on the clocking block event of the
  instance the handle or view is bound to when the wait arms; chandle inputs are illegal (SV §§6.14, 14.5). Clockvars are written only by synchronous
  drives: blocking, compound, concatenated and `#d`-delayed writes are
  prohibited by SV §14.16. Skews must be constant expressions (SV §14.4);
  runtime skews are language-illegal.
  SV ch.14 **[SV-2005]**.
- 🟨 **Process control** — `process::self/status/kill/suspend/resume/await`
  retain identity, wait conditions, descendant cleanup and terminal status;
  `status()` is a `process::state` value with its enum methods. Handles live
  in process variables, fixed and resizable arrays, class properties, record
  members, input/output/inout/`ref`/`const ref` formals, function results and
  fork-shared task variables and formals and mailbox messages (`get`/`peek`);
  module handles wake `wait (p != null)` and `@(p)`; `srandom`,
  `get_randstate` and `set_randstate` act on the named process's stream
  ([sim_015](../tests/fixtures/sim/feature_completion/sim_015/readme.md)).
  Methods through a null handle and `await` on the current process end the
  simulation with an error. In a static initializer `self()` returns the
  process running static initialization, one per instance or package
  (S13-D7). `resume()` resensitizes a process suspended on an
  event control (an occurrence while it is suspended is not delivered), and
  completes a wait condition that became true or a delay that transpired.
  A process that suspends itself stops at the call and continues after it on
  `resume()` (decision CS-D8). A process suspended in semaphore `get` or mailbox `get`/`peek`/`put` keeps
  its queue place and stays a candidate for keys, messages or space; it takes
  them while suspended and continues on `resume()` (decision AB-N1). Disabling the named block that forms a whole fork branch ends
  that process `KILLED`; a disabled block followed by more statements does not
  end its process
  ([ki_lrm_audit_b](../tests/fixtures/sim/feature_completion/ki_lrm_audit_b/readme.md)).
  Handles in plain storage stay allocated until
  teardown, and `status()` in wait or sensitivity expressions, `ref` formals
  bound to plain storage and `try_get` into process variables reject
  ([known issues](known_issues.md#process-handles-in-plain-handle-storage-stay-allocated-until-teardown)).
  SV §9.7 **[SV-2005]**.
- 🟨 **Semaphores** — `new/get/put/try_get`, zero-key operations, blocking
  requests served first-fit in arrival order, keys taken at the grant
  (decision AB-N4), cancellation cleanup, automatic task-handle arguments and fixed/resizable
  semaphore arrays (handles copied, never the semaphore) are represented.
  Task semaphore variables are shared with fork branches; output and inout
  semaphore formals copy out into container elements selected at call start
  ([sim_016](../tests/fixtures/sim/feature_completion/sim_016/readme.md)).
  Semaphore members of module, block and automatic records, record arrays and
  record formals hold handles to shared semaphores; `ref` semaphore and mailbox
  formals bind array elements
  ([sim_016](../tests/fixtures/sim/feature_completion/sim_016/readme.md)).
  Record ports with semaphore members
  ([known issue](known_issues.md#native-record-values-outside-by-value-subroutine-storage))
  reject (SIM-016). SV §15.3 **[SV-2005]**.
- 🟨 **Mailboxes** — Typed/untyped bounded/unbounded FIFO
  `new/num/put/get/peek/try_put/try_get/try_peek` supports packed, real/shortreal,
  string, record (string/real/queue/class members, nested), queue, dynamic-array
  and pattern-built unpacked-array messages as deep copies, and class, event,
  process, virtual-interface and mailbox handles by identity; untyped mailboxes
  match nominal and SV 6.22 equivalent types, and a string literal put into one
  matches a string variable (AB-O4). Empty, full and mismatch differ;
  failed calls preserve message and destination, peek does not consume. Element,
  member and select destinations keep the selectors of the call. The put that
  wakes a blocked receiver completes its get: whole packed, real and string
  storage (also an unpacked-record member, a class property or a `ref`
  formal) and class handles are written then, a changed handle publishing its
  event; element, select and whole-aggregate destinations are written on
  resume; a receiver killed first keeps its message (decision AB-O3). Mailbox handles work in arrays, queues, record members, class properties
  and by-value/`ref` formals
  ([sim_017](../tests/fixtures/sim/feature_completion/sim_017/readme.md)).
  Aggregate `try_put/try_get/try_peek` work as statements, in assignments,
  system-task arguments, `if` and loop conditions and loop steps; one in a
  loop condition retrieves and copies out at every test, one in a skipped
  `&&`/`||`/`->` operand or `?:` arm never runs. Associative-array messages,
  whole unpacked-array variable operands (both non-singular, rejected by
  industry-standard behaviour too) and aggregate try methods in other
  expressions reject (see known issues).
  SV §15.4 **[SV-2005]**.

### Assertions and sampled values — partial

- 🟦 **Immediate assertions** — Ordinary `assert/assume/cover` evaluates its
  condition once with four-state truth and executes the selected admitted action.
  Actions inherit the restrictions of their containing process/subroutine and
  statement kinds. SV §16.3 **[SV-2005]**.
- 🟨 **Deferred immediate assertions** — `assert/assume/cover #0` run in
  processes, static and automatic tasks and functions called from any number
  of processes, class methods, programs, final procedures and as module items
  (always_comb sensitivity, S36-D7). Each execution queues one report on its
  process's queue with issue-time copies of by-value arguments (packed, real,
  string, chandle, class handle, packed/unpacked structs, fixed arrays, and a
  method call's receiver unless it names static storage, S36-D3); `ref`/`const
  ref` actuals and a static receiver are read in the Reactive region. Resuming from an event control or wait statement,
  re-triggering, `disable` of the assertion or of the procedure's outermost
  scope flush pending reports; Observed matures them and the
  [deferred-action lowerer](../src/sim/codegen/lowering/statements/assertions.rs)'s
  single calls (tasks, void functions, display/severity tasks, `$fatal`,
  `$finish`, `$stop`) execute once in Reactive. `$assertoff` keeps queued
  reports; `$assertkill` flushes unmatured ones (S36-D5). Reports still queued
  at `$finish` are dropped (S36-D6). Final-procedure
  reports run when the procedure returns (S36-D4)
  ([sim_036](../tests/fixtures/sim/feature_completion/sim_036/readme.md)).
  Queue, dynamic/associative array and event value arguments and
  virtual-interface method actions reject
  ([known issue](known_issues.md#deferred-assertion-actions-with-container-event-or-virtual-interface-arguments)).
  Output/inout formals, automatic or dynamic `ref` actuals and multi-statement
  actions are prohibited by SV §16.4 and stay located errors; post-2009
  `assert final` remains edition-gated. SV §16.4 **[SV-2009]**.

🟨 **Concurrent assertions** support the following bounded forms (SV ch.16, Annex F):

| Area | Implemented forms |
| --- | --- |
| Attempts and actions | Preponed packed sampling (`$countones`, `$onehot`, `$onehot0` and `$isunknown` of sampled values included, [ki_uvm_run](../tests/fixtures/sim/feature_completion/ki_uvm_run/readme.md)), Observed resolution, overlapping attempts, vacuity accounting and Reactive actions. `cover sequence` runs its pass statement for every nonempty match of an attempt (SV §16.15.3). An implication attempt `R \|-> P` reports one result (SV §16.13.6): a failure as soon as one consequent started by a match of `R` fails, otherwise a success once `R` can match no more and every such consequent has succeeded; an antecedent that can always match again (`b[->1:$]`) leaves the attempt pending. A procedural `expect` starts exactly one attempt (SV §16.18) and runs its action block in the calling process after it resumes, so the block can assign the caller's automatic variables. Action blocks may contain timing controls; each execution is its own process, so overlapping actions suspend independently while new attempts continue. Each assertion of an `initial` procedure made only of concurrent assertions (labeled or not, in any nesting of `begin`-`end` blocks) starts one attempt (SV §16.15.6, [AH-D1](lrm_decisions.md#assertion-procedure-shapes-follow-up-to-sim-038-and-sim-039)). At the end of simulation a pending attempt that waits on an `s_eventually` obligation fails and every other pending attempt, with weak or other strong obligations, ends without a result ([SIM-038](../tests/fixtures/sim/feature_completion/sim_038/readme.md), [decisions S38-D1-D10](lrm_decisions.md#ordinary-properties-actions-and-expect-sim-038), A13-D7). A `cover property` counts every success except the vacuous success of an implication or else-less `if` (S38-D10). `restrict property` is accepted everywhere a concurrent assertion may appear and, as SV §16.15.4 requires, is not verified in simulation; `llg` reports each such statement once as an `ELAB-005` INFO. |
| Function calls | Calls of functions with input and `const ref` formals in every Boolean position (antecedent, consequent, sequence and repetition operands, local variable actuals and declaration assignments, named sequence and property actuals, `disable iff`, `default disable iff`, clock `iff`, cover, assume, `expect`, and the arguments of sampled value functions, global clocking future functions included, also procedural `$sampled`), nested calls, casts, package and static class functions, constant actuals: the call runs inline in the read-only assertion evaluation with sampled actuals and a body that reads current values, sampled ones in a sampled value function argument ([AC-D1](lrm_decisions.md#function-calls-in-concurrent-assertions-simb-assert)); a disable condition or clock `iff` reads current values throughout; a match item's local variable assignment calls its function as an ordinary call, as before ([function_calls](../tests/fixtures/sim/concurrent_assertions/readme.md)). Calls with side effects or kept state are compile errors (SV §16.6, [AC-D2](lrm_decisions.md#function-calls-in-concurrent-assertions-simb-assert)); static functions with static variables, DPI imports, class methods through an object, string/chandle/event/container formals, bodies that read queues, dynamic or associative arrays or class objects, and calls nesting deeper than 32 are rejected with their location. |
| Clock/disable flow | Every clocking event form as an assertion clock (SV §§14.13-14.14, 16.5, 16.14): edges, `edge`, value changes, event lists, bit selects, clocking-block events, `iff` gates (leading or not) and `$global_clock`, each ticking at most once per time step ([A13-D5](lrm_decisions.md#multiclock-and-recursive-assertions-adv-013)); an edge whose `iff` condition is false at the edge is no clock tick. Clock flow of SV §16.14.3 and Annex F.5.1 across operators, parentheses, juxtaposed clocks and instances, with semantic leading clocks (SV §16.17.1), nearest default-clock inheritance and procedure clocks (an inferred `edge` clock included, SV §16.15.6); `$inferred_clock`/`$inferred_disable` formal defaults resolve at the instance (SV §16.15.7, A13-D6). `disable iff` takes any side-effect-free Boolean expression of current values (a non-signal condition becomes a hidden continuously driven net) and acts asynchronously; an attempt tests it when the Observed region evaluates the attempt, so a reset changed at the attempt's clock edge counts with its new value ([SB-D1](lrm_decisions.md#disable-conditions-and-continuous-targets-simb-defects-1)); `default disable iff` applies to the concurrent assertions of its module and generate blocks without their own `disable iff` (not to child instances or `expect`, SV §16.16). `accept_on/reject_on` (nestable anywhere in a property) act in the time step their condition holds, read with its current value after that step's clock ticks, and with its sampled value at a tick where an evaluation starts or ends ([S38-D13](lrm_decisions.md#ordinary-properties-actions-and-expect-sim-038)); `sync_accept_on/sync_reject_on` at clock ticks (SV §16.13.14). |
| Sequences | Multiclocked concatenation with `##1`/`##0` between clocks (SV §16.14.1), with the 16.14.1 restrictions diagnosed; per clock, composition under Annex F: nested `##` concatenation with fixed, ranged and unbounded delays; consecutive repetition of Booleans and of whole sequences (`[*m:n]`, `[*]`, `[+]`, empty-admitting bodies) and nonconsecutive/goto repetition; empty matches; `or`; multi-cycle `and`, `intersect`, `throughout` and `within` (runtime joins that pair operand endpoints and drop threads that can no longer pair); `first_match`. Matches are counted with multiplicity (SV §§16.9.5, 16.9.7, 16.9.8): each `or` operand, each pair of `and`/`intersect` operand matches and each delay or repetition choice is a distinct match, observable through `cover sequence` and once-per-match match items; ways of matching the empty word count once. Live sequence threads are bounded by `LLG_SEQUENCE_THREAD_LIMIT` (default 1,000,000); exhaustion is a reported execution error. |
| Properties and instances | Every property operator of SV §16.13, singly or multiply clocked (SV §16.14.2, coincident and separate ticks of irregular clocks, [ADV-013](../tests/fixtures/sim/feature_completion/adv_013/readme.md), [decisions A13-D1-D8](lrm_decisions.md#multiclock-and-recursive-assertions-adv-013)): sequence properties with `strong`/`weak` and the assertion-kind default, `not`, `and`, `or`, `implies`, `iff`, `\|->`/`\|=>` with property consequents, `#-#`/`#=#`, `if`/`if-else`, `case`, `nexttime`/`s_nexttime [n]`, `always`/`always [m:n]`/`always [m:$]`, `s_always [m:n]`, `eventually [m:n]`, `s_eventually`/`s_eventually [m:n]`/`[m:$]`, `until`/`s_until`/`until_with`/`s_until_with` and nested aborts, evaluated per attempt by the runtime property engine with 16.15.8 vacuity. Recursive properties (SV §16.13.17), including mutual recursion, recursion across clocks and under aborts, run as calls of an earlier expansion with the same actuals (Annex F.7); local variable formals and declared locals with declaration assignments are passed by value, one copy per recursion level and per semantic leading clock (SV §§16.8.2, 16.10, 16.14.7, [A13-D8](lrm_decisions.md#multiclock-and-recursive-assertions-adv-013); remaining shapes in the [known issue](known_issues.md#multiclock-and-recursive-assertion-limits-after-adv-013)); locals flow through nested implications, and `if`/`case` conditions may read them; the four 16.13.17 restrictions are diagnosed. Single-clock results are checked against an Annex F interpreter on every two-signal trace of length 5, and multiclocked and recursive ones against an Annex F interpreter on randomized traces of two irregular clocks. Named sequence/property instances take positional/named/default arguments. |
| Locals and match items | Local input, output and inout formals of sequences and local input formals of properties (SV §§16.8.2, 16.13.19), and declared locals with declaration assignments, initialized per attempt in the order of SV §16.10; an instance below the attempt's first tick or with an output/inout formal lowers as its §16.8.2 inlined form, copying back on every matching thread. Ordered assignment/increment items, selected-local targets (`v[3:0] = e`) and items of repeated bodies (`(a, x += d)[*3]`, `[*0:$]`) run on each thread's own locals. Subroutine calls attached to a match (tasks, void functions, system tasks, DPI-C imports) copy their by-value arguments into an owned frame when the match is evaluated and run in the Reactive region (SV §16.11). Property locals read only after the property attempt starts, e.g. inside `always`, are rejected ([SIM-039 fixtures](../tests/fixtures/sim/feature_completion/sim_039/readme.md), [decisions S39-D8, S39-D9](lrm_decisions.md#assertion-locals-match-items-end-points-and-action-controls-sim-039)). |
| Procedural assertions | Concurrent assertions in procedural code (SV §16.15.6) queue one pending instance per execution on their process: a process resuming from an event control or wait, an `always_comb`/`always_latch` re-run and a disable of the outermost scope flush the queue, `disable` of the assertion label clears its instances, and matured instances begin one attempt each at their leading clock in the Observed region (at once when the clock ticked in the time step, also for instances queued after a clocking block event or by program code). The clock is inferred from the procedure (§16.15.6 a)-c), `iff` included) before default clocking. `$assertoff` stops new instances and `$assertkill` discards queued and matured ones (decisions S99-D1 to S99-D5). Each instance saves the values of the automatic variables (formals of automatic subroutines included) and `const'` casts it reads when it is queued, and its attempt and action blocks read them (SV §16.15.6.1); an `expect` saves those of its property when it starts. Assertion-only `initial` procedures start one attempt per assertion. |
| Control | Bounded blocking `expect`; `$asserton/$assertoff/$assertkill` and the six action controls `$assertpasson/off`, `$assertfailon/off`, `$assertnonvacuouson` and `$assertvacuousoff` (SV §§20.11-20.12) at level 0, on concurrent, immediate, deferred and `expect` assertions, selected by module instance, generate block, named block, subroutine or assertion name; action controls never change the result counters; `$asserton` or a VPI enable after a clock tick and before that time step's Observed region lets the tick begin an attempt, also on a gated clock, whose gate is evaluated at the enable, and a null pass statement is no action ([ki_simb_defects_6](../tests/fixtures/sim/feature_completion/ki_simb_defects_6/readme.md), [ki_simb_defects_7](../tests/fixtures/sim/feature_completion/ki_simb_defects_7/readme.md)). Sequence end points: `.triggered` in assertions (same ending clock) and procedural code, `.matched` across clocks, `@(seq)` and `wait(seq.triggered)`, with the Observed-region and time-step lifetimes of SV §§9.4.2.4, 9.4.4 and 16.14.6, also through DPI-C exports ([decisions S39-D1-D7](lrm_decisions.md#assertion-locals-match-items-end-points-and-action-controls-sim-039)). Levels other than 0 are a runtime error. Internal post-2009 level-0 ON/OFF/KILL `$assertcontrol` support is not admitted by either target edition. |

Local-variable assignments inside `and`/`intersect`/`throughout`/`within`
operands, differently clocked operands of those operators, local variables
passed to sequence end points, match-item tasks with timing controls,
unsupported expanded bodies, conflicting clock/disable metadata, recursive
properties with local variable formals (SV §16.13.17), a property local with a
declaration assignment under two semantic leading clocks (SV §16.10), an
automatic variable or `const'` cast of a procedural concurrent assertion read
where the assertion is evaluated outside its instances' attempts (a sampled
value function's argument, a `disable iff` condition, a clock's `iff`, an
assertion with global clocking future functions or a procedural checker's
assertion) and invalid scopes/arguments
remain rejected by the
[assertion lowerer](../src/sim/codegen/lowering/assertions.rs)
([known issue](known_issues.md#assertion-locals-in-join-operands-and-end-points)).

🟨 **Sampled functions** — `$sampled/$rose/$fell/$stable/$changed/$past` and
2009 global-clock history/status forms support explicit, inferred, default and
global clocking events of any legal form: single packed-signal edges and, via a
synthetic waiting process, event lists, `edge`, value changes, expression edges,
named and clocking-block events, `iff` clocks and complex default/global
clocking. Calls that read one expression on one clock and gate share one
bounded history ring sized by the deepest `$past`, reused in place, so memory
is independent of simulated time. `$past` counts clock time steps strictly
before its evaluation (repeated ticks in a step count once) and returns the
initial value (declaration value or type default) before enough ticks; value
change functions compare the calling step's Preponed value with the most
recent strictly earlier tick, also between edges; a `vpiAssertionReset`
keeps the history (A17-D8). `iff` and the `$past` gate
read current values when the clock occurs. Outside any assertion, a
procedural `$sampled` returns the Preponed value of every packed or real signal
it reads, registered without per-slot history. A model keeps a Preponed value
only of the signals sampled contexts read (assertion operands, sampled value
functions and the bodies of functions in their arguments). A selection of a cell of a
static fixed unpacked array (multidimensional, packed selections of the cell,
real, net, enum and packed structure elements) is sampled with its index, as
an argument and as a concurrent assertion operand: an X, Z or out-of-range
sampled index reads the element default (§§16.5, 16.6.1, 7.4.6,
[S35-D1](lrm_decisions.md#sampled-values-of-array-cells-sampled-array-cells)).
Arrays below the descriptor size that a sampled expression selects keep a
Preponed image of their cells; no other array pays anything
([trade-off](sim_performance_tradeoffs.md#preponed-images-of-sampled-array-cells)).
Real, shortreal and realtime arguments of `$past`, `$stable` and `$changed`
(variables, real cells and real expressions, with any depth, gate or clock)
keep a history of their exact 64-bit images: `$past` returns the sampled real
and the value change functions compare the images bit for bit (user decision
[AA-D8](lrm_decisions.md#concurrent-assertions-and-sampled-values-audit-a),
as industry-standard behaviour does, although §16.6.1 excludes noninteger
operands). Real operands anywhere in `$rose`, `$fell` and the global clocking
functions (AA-D7), and string, event, chandle, class, dynamic and associative
array arguments, are diagnosed as illegal (§16.6.1); whole fixed unpacked arrays, unpacked structures,
queues, and elements of queues, dynamic and associative arrays (also as
concurrent assertion operands) are located unsupported
rejections ([known issue](known_issues.md#sampled-value-arguments-without-sampled-storage),
[SIM-035 fixtures](../tests/fixtures/sim/feature_completion/sim_035/readme.md)).
The future global functions `$future_gclk`, `$rising_gclk`, `$falling_gclk`,
`$steady_gclk` and `$changing_gclk` (§16.9.4) read the sampled value at the
first global clock tick strictly after the calling time step, also from
assertion clocks that do not tick with the global clock: an assertion calling
them captures the operands of each clock event and evaluates the event at
that tick, so its actions run there, while `disable iff`, `$assertkill`,
`$assertoff` and the action controls act with respect to the attempt's own
interval; ticks after the last global clock tick are never evaluated
([adv_014](../tests/fixtures/sim/feature_completion/adv_014/readme.md),
[decisions A14-D1-D4](lrm_decisions.md#global-clocking-future-sampled-value-functions-adv-014)).
Pending evaluations count against `LLG_SEQUENCE_THREAD_LIMIT`. Nesting, match
items, action blocks, procedural code and missing global clocking are
frontend errors; `expect`, asynchronous `accept_on`/`reject_on`, sequence
end points, real operands, system and sampled value functions of future
values, `inside` and procedural assertions with saved automatic values with
these functions are located rejections
([known issue](known_issues.md#global-clocking-future-sampled-value-function-limits)).
`$global_clock` is a clocking event wherever one may appear (§14.14), and `$inferred_clock`/
`$inferred_disable` formal defaults resolve at the instance (§16.15.7)
([adv_013](../tests/fixtures/sim/feature_completion/adv_013/readme.md)).
SV §§16.9.3–16.9.4, 20.13 **[SV-2005]**.

### Foreign interfaces and missing infrastructure

- 🟨 **DPI-C imports** — Scalar bit/logic/reg, integral, real/shortreal,
  chandle and string signatures; packed vectors of any width as canonical
  `svBitVecVal`/`svLogicVecVal` chunks (integer, `time`, packed structures,
  unions and enums included); sized unpacked arrays and structures in the C
  compiler's layout (H.7.8), their `real`, `shortreal`, `string` and
  `chandle` leaves included (Table H.1, H.8.10.1; S40-D8); and open arrays
  with any number of open unpacked dimensions, a sized or unsized packed part
  and structure, real, string or chandle elements, passed as
  `svOpenArrayHandle` with the actual's ranges (35.5.6.1, H.12). A dynamic
  array is the actual of an input or inout open array with the size it has
  at the call (7.7, S40-D9). Every
  `svdpi.h` canonical-access, bit/part-select, array-query and open-array
  element routine of H.11-H.12 is provided, plus `svDpiVersion`
  ("1800-2005") and the time services `svGetTime`, `svGetTimeUnit` and
  `svGetTimePrecision`, which answer for the time scale of the scope they
  are given (S40-D7). An element access with the wrong number of indices ends the
  run and abandons the import's C code at the access (S40-D6), and the end of
  the run in an exported subroutine abandons the C code of the whole chain
  (S41-D9). DPI-C libraries compile against the `svdpi.h` that llg
  writes beside the generated model (`--gen-only` shows it); it is the Annex I
  header with `<inttypes.h>` for the fixed-width types on every host (I.2).
  `byte` is C `char` (Table H.1) in llg's prototypes; its signedness is the
  ABI's (unsigned on AArch64 Linux, PowerPC and RISC-V), so C code reads a
  `byte` through `signed char` or an explicit sign extension, while llg
  converts every foreign byte to the signed SV value itself.
  The C side gets a thunk-owned copy, never simulator storage;
  inputs are copied in before the call, outputs and inouts copied out in
  declaration order after it (each copy a cancellation boundary) and the
  result assigned last; output formals start at X or 0, and record outputs
  with every byte zero (decisions S40-D1..D4 in
  [lrm_decisions.md](lrm_decisions.md)). An imported task that
  returns nonzero without a disable is a fatal error (35.9, S40-D5). An import
  no `--dpi-lib` library defines, a library calling an `svdpi.h` routine llg
  does not provide (the SV3.1a H.13 forms) or a library calling
  a symbol the design does not export fails the build with an error that
  names the symbol. Remaining limits:
  [known issue](known_issues.md#dpi-c-import-limits-sim-040). Exports and
  context call chains: next item. Ref directions, event/class/unpacked-union
  formals, packed or enum results, open arrays in exports and mismatched
  signatures for one C name are rejected by the frontend (SV §§35.5.1.2,
  35.5.4-35.5.6). Fixtures:
  [sim_040](../tests/fixtures/sim/feature_completion/sim_040/readme.md).
  SV ch.35, Annex H **[SV-2005]**.
- 🟨 **DPI-C exports and context call chains** — `export "DPI-C"` functions
  and tasks of modules, interfaces, programs, generate blocks and
  packages, with the import signature rules for formals and results. Every
  exported C identifier is one C entry point with the Annex H prototype that
  runs the instance of the current context scope; each scope declaring DPI
  imports or exports has a stable `svScope` named by its hierarchical path
  (`tb.g[0].c`). Context imports run in their declaring scope; each crossing
  saves and restores the chain's scope, so after an export returns the chain
  is back in the scope it had (35.5.3, S41-D1). `svGetScope`, `svSetScope`,
  `svGetScopeFromName`, `svGetNameFromScope`, `svPutUserData`,
  `svGetUserData`, `svGetCallerInfo` (every import: file and line, S41-D3),
  `svIsDisabledState` and `svAckDisabledState` are provided. Exports nest
  (SV -> C -> SV -> C) under the 256-call recursion limit, convert arguments
  with the import layout tables and copy outputs back in declaration order
  (S41-D2); a noncontext import has no scope (S41-D3). An export task that
  disables the caller returns 1 and the disable protocol is checked (35.9;
  S41-D5): a missing acknowledgement, an export call after a disable, an
  export call from a noncontext import (S41-D6) or from a scope that does not
  export it (S41-D7) is a fatal error. An exported task called from an
  imported function runs (S41-D8). Context imports carry the effects of every
  exported body (stores, disables, `$finish`), so the optimizer and process
  cancellation treat them as barriers; noncontext and pure imports keep their
  declared properties. Exported tasks may consume time (delays, event
  controls, waits, forks; ADV-018): the C code of each suspended chain keeps
  its own native stack on a foreign call context while the calling process
  suspends, so chains resume in any order, nest (C -> SV -> C -> SV) and keep
  their scope across the suspension
  ([foreign call contexts](../src/sim/rt/foreign_contexts/readme.md)). A
  disable around a suspended chain follows 35.9, a kill unwinds it through
  the same protocol (A18-D1), the end of the simulation leaves it suspended
  (A18-D2), and an imported function calling such a task is a fatal error
  (A18-D3). Only context imported tasks of a design with such an export pay
  for the context switch; fixtures:
  [adv_018](../tests/fixtures/sim/feature_completion/adv_018/readme.md).
  On Windows a companion DLL links against the model's import library
  (`llg --dpi-import-lib`) and `--dpi-lib` takes the DLL's import library; a
  static archive works on every host; limits:
  [known issue](known_issues.md#dpi-c-export-limits-sim-041). Fixtures:
  [sim_041](../tests/fixtures/sim/feature_completion/sim_041/readme.md).
  SV 35.5.3, 35.7-35.9, Annex H.9 **[SV-2005]**.
- 🚫 **PLI 1.0 TF/ACC** — The legacy `tf_*` and `acc_*` routines, the
  `veriusertfs` registration table and the `veriuser.h` / `acc_user.h` headers
  are unsupported by design; `llg` ships none of them. A DPI/VPI library given
  to `--dpi-lib` that names `veriusertfs` or a PLI 1.0 `tf_*`/`acc_*` routine
  fails the model build with `invalid DPI-C library <path>: unsupported: the PLI
  1.0 TF/ACC interface (`tf_getp`) is not supported by llg`. The check scans
  the library's symbol strings, so it cannot see a library that spells the
  names only in a form the scan does not recognize (an obfuscated or
  runtime-computed name), a source file that merely includes the old headers
  without being linked, or a user system task that was never registered (the
  frontend already rejects an unknown `$name`). Use VPI (`vlog_startup_routines`)
  or DPI-C instead. V ch.20–23, Annex E–F.
- 🟨 **PLI/VPI bridge** — The object types, properties, relations and
  iterations served per object are listed in
  [`src/sim/rt/vpi_catalog.txt`](../src/sim/rt/vpi_catalog.txt), the single
  source of truth for the VPI object model; a query it does not list fails
  with a `vpi_chk_error` error (ADV-019 A03, decision A19-D26); every
  applicable row is implemented, an extension, refused on purpose (`error`,
  decision A19-D65), `n/a`, or `unsupported` with its reason (statement
  processes, structure net members, switch values, class object names and
  specparam expressions: A19-D62..D66; after the ADV-019 closure and
  `vpi_put_value` to a sequential UDP, A19-D74, no row stays unsupported; a frame's
  `vpiOrigin` and `vpiAutomatics` are served, decisions A19-D75..D78, with the
  elements of dynamic, queue and associative array automatics, the values of
  string and real `ref` formals and the field count of unpacked structures,
  A19-D82; the elements of fixed-size automatic arrays and array formals, by
  value and `ref`, with `vpiVarSelect` of container elements, A19-D83; the
  members of unpacked structure automatics and automatics by name (the
  innermost activation), A19-D84; a
  scope's `vpiImport`, decision A19-D79, and the event array properties of
  class definitions and objects, decision A19-D80, with the imports of class
  methods and the events of a definition's event array property, A19-D85; the
  source locations of class properties, container elements, ranges and the
  range bounds and indices made per request, and the identity of ranges and
  those constants, A19-D86; sparse fixed-size arrays, class methods by
  name with their statements, the members of record automatics and of
  wide or sparse automatic arrays, and the locals of a task's or function's
  blocks while the block runs, A19-D88). A generated
  object catalog and the common VPI routines (SIM-042): `vpi_handle_by_name` (full names from the top, names
  relative to a scope, constant element/bit/part selects in the name, and
  associative array elements by integral or string key, `tb.aa["x"]`, decision A19-D81),
  `vpi_handle_by_index`/`_multi_index`, `vpi_handle` (`vpiParent`, `vpiScope`,
  `vpiModule`, `vpiLeftRange`/`vpiRightRange`, `vpiIndex`, `vpiLowConn`,
  `vpiUserSystf`, `vpiSysTfCall`), `vpi_iterate`/`vpi_scan` (modules from NULL,
  `vpiModule`, `vpiInternalScope`, `vpiVariables`, `vpiNet`, `vpiReg` and the
  other variable types, `vpiParameter`, `vpiPort`, `vpiRange`, array elements,
  `vpiBit`, `vpiArgument`), `vpi_get`/`vpi_get_str` type, name, size, range,
  sign, direction, net type, array and port properties, `vpi_compare_objects`,
  `vpi_release_handle`/`vpi_free_object` and `vpi_get_vlog_info`. The
  multichannel-descriptor routines `vpi_mcd_open/close/name/printf/vprintf/flush`
  share the `$fopen` table with the built-in file tasks (ADV-020, decisions
  A20-D1..D4). `vpi_user.h` and `sv_vpi_user.h` declare every IEEE 1800-2009
  Annex K/M routine and the model defines each, so applications written for
  the full headers link; `vpi_get_data`/`vpi_put_data` are not supported and
  fail with a `vpi_chk_error` error (`docs/known_issues.md`).
  Delay objects (VPI-F8, decisions A20-D16..D19): `vpiDelay` gives the delay
  expressions of primitives, primitive arrays, continuous assignments, nets,
  module paths, timing checks and delay controls; `vpi_get_delays` reads
  them all and `vpi_put_delays` writes paths, checks, primitives (also
  runtime-valued ones), module input port delays of input and inout ports
  and port bits, and intermodule paths from `vpi_handle_multi(vpiInterModPath,
  out, in)`. Port and intermodule path delays use a run-time interconnect
  stage on the port's net, created by the first write, so models that never
  write one pay nothing. A model merges a port between two nets as without
  VPI (A21-D6), which leaves the port no net of its own: such a port refuses
  delays unless the model is generated with `--vpi-port-delays`, which keeps
  every input and output port separate.
  `vpi_get_value_array`/`vpi_put_value_array` (38.16, 38.35) read and write
  sections of static unpacked variable arrays (gets also net arrays) in every
  format the clauses define, with `vpiUserAllocFlag`, `vpiOneValue` and
  `vpiPropagateOff`, which stores without notifying fanouts (ADV-020,
  decisions A20-D5..D8). Delayed `vpi_put_value` writes reach string
  variables (A20-D22). `cbForce`/`cbRelease`
  run after every force or release statement (all statements with a NULL
  object, or those writing a variable, net, element, select, member or array
  element) with a `vpiForce`/`vpiRelease` handle whose `vpiLhs` is the
  forced object and the left-hand value; `cbDisable` runs when `disable`
  ends a named block, named fork or task, or a block enclosing a registered
  system task call; `cbAssign`/`cbDeassign` are refused (no procedural
  `assign`/`deassign`);
  `vpiModPath` objects (one per input and output pair of a path
  declaration) and `vpiTchk` objects iterate from instances with their terms, edges, conditions, path type, polarities, `vpiModPathHasIfNone`,
  `vpiTchkType` and notifier (37.35, 37.36; decisions A19-D9, A19-D10);
  `vpi_get_delays`/`vpi_put_delays` (38.10, 38.32) read and write path,
  timing check and primitive delays with every `mtm_flag`, `append_flag`
  and `pulsere_flag` mode through the SDF annotation path, and read
  continuous assignment, net and delay control delays; `cbTchkViolation`
  runs for each reported violation (VPI-T1, decisions A20-D12..D15; delay
  objects A20-D16..D19);
  `vpi_control(vpiReset/vpiSetInteractiveScope)` fail (A20-D9..D11). Objects are
  modules, interfaces, generate scopes (SV 27.4 names), named blocks, ports,
  parameters, nets, variables with their exact types (`vpiIntVar`,
  `vpiBitVar`, `vpiByteVar`, `vpiTimeVar`, ...), unpacked arrays and their
  elements, bit-selects and part-selects. Typespecs (ADV-019, 37.23):
  `vpiTypespec` of variables, nets, parameters and members gives logic, bit,
  integer-atom, time, real, string, chandle (also of class properties,
  structure members and typedefs), void (tagged union members), enum,
  struct, union, packed array and array typespecs (A19-D90; a reference
  object has none, as 1800-2009 defines no interface typespec) (fixed, dynamic, queue and associative, with
  `vpiArrayType` and `vpiIndexTypespec`, A19-D60) with `vpiName` (the
  typedef name), `vpiTypedefAlias`,
  `vpiElemTypespec` (one dimension at a time), `vpiBaseTypespec` (named by
  the base type's typedef), `vpiRange`
  with `vpiLeftRange`/`vpiRightRange`, `vpiTypespecMember`, `vpiEnumConst`
  (name and value), `vpiPacked` (of tagged unions too), `vpiTagged` and
  `vpiVector`; structure and
  union members (37.24) are `vpiMember` objects with `vpiStructUnionMember`,
  `vpiParent`, `vpi_handle_by_name` paths (`tb.s.f`, `tb.arr[1].f`) and
  member values, writes and `cbValueChange`, packed or unpacked, nested and
  in elements of unpacked arrays of structures (decisions A19-D1..D4).
  Structure objects (ADV-019 family 2): `vpiHighConn` and `vpiPortType` of
  ports, the sizes of interface, unpacked and string ports (decision
  A19-D94), port bits (`vpiBit`, `vpiPortBit`, by index, decision A19-D93),
  interface and modport ports whose connections are `vpiRefObj` objects
  with `vpiActual`, `vpiModport`, port directions and the `vpiRefObj` low
  connection of a `ref` port, logic variables with several packed
  dimensions as `vpiReg` and the element objects of string-array actuals
  (decision A19-D95),
  instance arrays (`vpiModuleArray`, `vpiInterfaceArray`, `vpiGateArray`,
  `vpiSwitchArray`, `vpiUdpArray`) with `vpiRange`, element iteration,
  `vpi_handle_by_index` and the elements' `vpiIndex`, primitives (`vpiGate`,
  `vpiSwitch`, `vpiUdp`, `vpiPrimType`, `vpiPrimTerm` terminals with
  `vpiExpr`, output value; `vpi_put_value` sets a sequential UDP with no
  delay, decision A19-D74), `vpiContAssign` with `vpiLhs`/`vpiRhs` and its
  value, processes (`vpiProcess`: `vpiInitial`, `vpiAlways` with
  `vpiAlwaysType`, `vpiFinal`), task and function declarations
  (`vpiTaskFunc`, scopes with `vpiFuncType`, `vpiSize`, `vpiAutomatic`) and
  named events (`vpiNamedEvent`: `vpi_put_value` triggers, `cbValueChange`
  runs at each trigger) and named event arrays (`vpiNamedEventArray` with
  element access by index and name, decision A19-D69), decisions
  A19-D5..D8.
  Expression and statement objects (ADV-019 families 3 and 4, 37.54-37.74):
  right-hand sides, connections, terminals and system task arguments that
  are not whole objects are expression trees: `vpiOperation` (`vpiOpType`,
  `vpiOperand`), `vpiConstant` (`vpiConstType`), `vpiBitSelect`,
  `vpiPartSelect`, `vpiIndexedPartSelect` and `vpiVarSelect` (`vpiParent`,
  `vpiIndex`, ranges, `vpiConstantSelect`), `vpiFuncCall` and
  `vpiSysFuncCall` (`vpiArgument`, `vpiFunction`), each with `vpiSize`,
  `vpiDecompile` and a current value; a select is named by its text
  (`a[3:0]`, decision A19-D24). `vpiStmt` of processes, tasks,
  functions and named blocks gives the statement trees: begin and fork
  blocks, assignments (`vpiLhs`, `vpiRhs`, `vpiBlocking`, `vpiOpType`,
  delay, event and repeat controls), `if`, `case` with case items, loops
  (`for` with init and increment statements, `while`, `repeat`, `do`,
  `forever`, `foreach`), delay and event controls, waits, event triggers,
  task and system task calls, `disable`, `return`, `break`, `continue`,
  force and release, each with `vpiLineNo` and `vpiFile`. Built from
  compact static tables only for VPI models; decisions A19-D11..D13.
  Dynamic objects (VPI-O4; 37.17, 37.27-37.29, 38.36.1): static string,
  chandle and class variables, fixed-size arrays of them and of unpacked
  structures of any number of dimensions (decisions A19-D73, A19-D87),
  mailbox and semaphore `vpiWaitingProcesses`
  (decision A19-D71), virtual interface properties of classes
  (`vpiInterfaceDecl`, decision A19-D72) and dynamic, queue and associative arrays of
  instances, packages, named blocks and tasks are catalog objects (`vpiStringVar`, `vpiChandleVar`,
  `vpiClassVar`, `vpiArrayVar` with `vpiArrayType`); `vpiClassObj` reaches
  the class object with `vpiObjId`, `vpiClassTypespec` (declared and created
  class), `vpiAllocScheme` and its properties in `vpiVariables` (values,
  writes, nested class handles and arrays), `vpi_handle_by_name` paths
  (`tb.p.next.id`, `tb.q[0]`, `tb.aa[5]`); class typespecs and definitions
  give `vpiClassDefn`, `vpiExtends`, `vpiDerivedClasses`, `vpiClassType`
  and the declared properties; `vpi_iterate(vpiClassDefn)` lists the class
  definitions of the design or of a scope, with full names, scopes,
  `vpiVirtual`, methods (qualifiers, visibility, arguments), parameters,
  and the `vpiRandType`, `vpiIsRandomized`, `vpiVisibility` and
  `vpiConstantVariable` of properties and variables (decision A19-D36);
  constraints with their qualifiers, `constraint_mode` state and items
  (distributions, orderings, implications, constraint `if`s; A19-D37); array elements iterate with names, values,
  writes and `vpiIndex` (a string key: a `vpiStringConst` constant),
  selected by index or key at each access; nested containers list their
  innermost elements (`tb.qq[1][0]`), an element of an array of structures
  gives its members, and static class properties (variables and events,
  with the members and elements of a variable) are listed by objects and
  definitions under `tb.C::si` full names (decision A19-D87); the string, handle, unpacked array and container
  members of a structure (a module's, in any storage form including
  columns, of an element of an array or queue, or of a structure property)
  and fixed-size class instance properties are objects with their elements,
  names, values, writes and callbacks (decision A19-D89); string variables take
  `vpiStringVal` and `vpiIntVal` writes (A19-D25) and chandle variables read
  and write their 64-bit pointer image.
  `cbCreateObj`, `cbReclaimObj` and `cbEndOfObject` follow construction,
  shallow copies and collection; handles track objects without pinning
  them and are released when the collector reclaims the object;
  `cbValueChange` watches class variables (decisions A19-D21..D23) and
  chandle variables, reporting the new pointer image once per check;
  `cbSizeChange` (`vpiSuppressVal`) runs after each resize of a dynamic
  array, queue or associative array variable of a scope (decision A19-D91). Models
  without a VPI catalog emit no tables and no creation calls.
  `vpi_get_value` serves every Table
  38-3 format with exact X/Z; `vpi_put_value` writes through the storage APIs
  with no delay, inertial, transport and pure-transport delays (Active-region
  events of the target slot in scheduling order, decision S42-D5),
  `vpiReturnEvent`/`vpiCancelEvent`, force and release. User system tasks and
  functions run compiletf, sizetf (once per registration) and calltf with the
  38.34 return conventions and per-call-site user data; the values compiletf,
  calltf and callback routines return are ignored (decision S43-D13). Handles are
  generation-checked: stale, released or invalid handles give a
  `vpi_chk_error` level, never a use-after-free. Applications load from
  `LLG_VPI_PLUGIN` (a Windows DLL links against the model's import library,
  `llg --dpi-import-lib`) or link as a static archive with `--dpi-lib`, and
  start before the static initializers, which may call user system functions
  (decision S43-D12). Decisions S42-D1..D13 and A19-D1..D13 in `docs/lrm_decisions.md`; limits in
  `docs/known_issues.md` ("VPI object model limits"). Callbacks (SIM-043):
  `cbValueChange` on variables, nets, ports, array elements, whole unpacked
  arrays (each element write, with its index) and bit/part selects (value,
  time and index per `s_cb_data`, at the check that sees a change, T1-D11);
  the time reasons in their Table 4-1 PLI regions (`cbAtStartOfSimTime`,
  `cbAfterDelay`, `cbNextSimTime` Pre-Active, a late zero-delay
  `cbAfterDelay` Inactive; `cbReadWriteSynch` Pre-NBA, then `cbNBASynch`
  last before NBA; `cbAtEndOfSimTime` Pre-Postponed;
  `cbReadOnlySynch` Postponed) with relative delays; `cbEndOfCompile`,
  `cbStartOfSimulation` and `cbEndOfSimulation` (once); `vpi_remove_cb` and
  `vpi_get_cb_info`, including registration and removal inside running
  callbacks. Read-only regions reject `vpi_put_value` and zero-delay time
  callbacks; `vpi_control(vpiStop/vpiFinish, level)` goes through the
  `$stop`/`$finish` lifecycle, also from `cbStartOfSimulation`. Decisions S43-D1..D10. The object catalog is
  emitted only with `--vpi`, `--dpi-lib` or a user system task call site.
  Registered packed/real system-function calls have direct
  expression-evaluation paths and may be `$strobe`/`$monitor` arguments (their
  design writes are rejected there); in event controls, waits and force
  sources (directly or through a function) the waiting process evaluates them
  like a context DPI import (ADV-020 `systf_evaluators`). Action callbacks
  (38.36.3, decision A20-D20): `cbError` runs for each run-time error and
  fatal error report, `cbPLIError` for each VPI routine error once the
  routine returned, `cbSignal` at the next safe point after a caught signal;
  `cbValueChange` with `vpiStrengthVal` reports net strengths and runs on
  strength-only changes (A20-D21; a known value with a strength range gives
  both ends, CS-D2). Assertion handles,
  their coverage counters and the coverage operations of `vpi_control`
  (SIM-046) are described under the coverage control API. Assertion
  callbacks and control (SV 39.4, 39.5, ADV-017): `vpi_register_assertion_cb`
  runs `cbAssertionStart`, `Success`, `VacuousSuccess`, `Failure`,
  `DisabledEvaluation` and `Kill` for every concurrent, immediate and
  deferred assertion (multiclock, global clocking future and checker-owned
  ones included), with the attempt start time, in step with the 40.5.3
  counters (a future-function assertion's attempt that starts while
  `disable iff` holds reports at the next global clock tick, A17-D7); the control reasons run from `vpi_control`, which implements
  every 39.5.1 system and 39.5.2 assertion operation, the system ones
  also on a `vpiCollection` made with `vpi_create` (decisions A17-D1..D3,
  A17-D6); the callbacks of one clock tick come in a defined order
  (A17-D9); the `cbAssertionSys*` reasons run at time zero after the
  procedures' first turns (A17-D10), at the end of the run and on the
  system controls. Assertion handles report `vpiFile`,
  `vpiLineNo`, `vpiColumn`, `vpiEndLine` and `vpiEndColumn`; in a model
  generated with `--vpi` they also reach their clocking event, disable
  condition, property (a `vpiPropertySpec` or `vpiPropertyInst`), condition
  and action statements, and `failExpr` names the property expression
  (A17-D4, 37.45-37.51). Sequence and property instances answer
  `vpiArgument` and their declaration, which a scope iterates with its
  formals; an instance that is an assertion's whole property takes start,
  success and failure callbacks (A17-D5). Step callbacks are not
  implemented and fail with a `vpi_chk_error` error. Sequence and property
  operators are operations with their operands, clocked sequences and
  properties, case properties and match items (A19-D59).
  A system function in a void cast (SV §13.4.1) is called as a function: a
  built-in runs its own lowering (a `$random(seed)` still updates `seed`) and
  a registered VPI function its calltf; only a discarded `string` result of a
  built-in is rejected at its position. A call nobody registered stops the run
  at startup naming its source file and line. A registration under the name
  of a built-in llg implements and the design calls stops the run at startup
  naming the built-in and its call (decision S99-D6; the SV §36.3.2 override
  is a [known issue](known_issues.md#vpi-object-model-limits-sim-042)); the
  built-ins llg does not implement are provided by such a registration
  ([sim_099](../tests/fixtures/sim/feature_completion/sim_099/readme.md)).
  String literal actuals of `string` formals reach the application as string
  constants and the scope operand of `$list` as a module handle; string variables passed to VPI are a located compile error.
  SV ch.36-38, V ch.20–27 **[1995/2001]**.
- 🟨 **Checkers** (ADV-015) — Static checker instances in modules,
  interfaces, programs, generate blocks and other checkers, and checkers
  injected by `bind`, run as their own hierarchy scopes (`%m`, VPI module
  scopes) with formals, checker variables, `always`/`initial`/`final`
  procedures, assertions, covers, `let`, functions, sequences, properties,
  default clocking/disable, covergroups and nested checkers. Checker
  procedures and action blocks run in Reactive and their nonblocking
  assignments mature in Re-NBA (17.7.3); they read formals as the sampled
  values of their actuals and substitute event formals directly (17.3,
  A15-D1), while deferred assertion items read current values (A15-D2).
  `$inferred_clock`/`$inferred_disable` defaults take the instantiation
  context's default clocking and disable, also through nested checkers. The
  17.5 statement restrictions and the 17.7.1 assignment rules (nonblocking
  only, own variables, longest static prefix, Single Assignment Rule) are
  located errors; the later revision's `always_ff`/`always_comb`/
  `always_latch` checker procedures and output formals are edition errors.
  A checker declared in `$unit` takes the `$unit` time scale (A15-D3).
  Free variables (17.7) start random unless initialized (an initialized
  active one keeps its value in the first time step, A15-D4); active free
  variables are solved on the constraint solver before the Observed region
  at their assume set clock events, or every time step without assumes, and
  read with current values (A15-D5); predicate assumptions constrain the
  solve, and an unsuccessful attempt leaves the values and lets the
  assumption fail. A formal passed to a `let` reads the sampled actual.
  A procedural checker instance (17.3.1) runs its procedures every time
  step and queues its static assertions, and those of its nested static
  checkers, on its procedure's procedural assertion queue whenever the
  instantiation executes; `$inferred_clock` takes the procedure's inferred
  clock (17.4). Sampled value functions of active free variables, unpacked,
  real and enum free variables and automatic or `const'` actuals of procedural checkers
  are located limits
  ([known issue](known_issues.md#checker-limits-after-adv-015);
  [adv_015](../tests/fixtures/sim/feature_completion/adv_015/readme.md)).
  SV ch.17 **[SV-2009]**.
- 🟨 **Functional coverage** (SIM-044, SIM-045, SIM-046) — Covergroup declarations in modules,
  interfaces, packages and classes (embedded, constructed only by the class
  `new`), instances created by `new` with `input` (integral, real, string and
  class handle) and `ref` arguments, and sampling by explicit `sample()`, a
  clocking event, `with function sample(...)` and `@@(begin/end x)` on a
  task, function or named block. A clocking event on module-level storage
  samples every instance from one sampler process; one that reads a
  covergroup argument or a property of the embedding object (`@(posedge
  vif.clk)` in a class) gets a waiter process per instance, owned by the
  instance rather than by the constructing process and armed inside `new()`
  (S44-D5, S44-D6).
  `type_option.strobe` samples once per time slot in the Postponed region
  (not for block events, S44-D9). An `end` block event also samples after
  `return` (S44-D7), not after a disable or a jump (`break`, `continue`,
  `return`) out of a named block, nested named blocks included (S44-D8,
  S44-D10). Coverpoints of at most 128 bits (values compared at full width)
  with automatic bins (enum
  cardinality, `auto_bin_max`, numeric order for signed values, S44-D2) and
  the 1800-2009 bins forms (19.5): single, `[]` and `[N]` value bins,
  `default`, `wildcard`, `ignore_bins` and `illegal_bins` (a run-time error
  that ends the run, final procedures included, S45-D3), `iff`-guarded bins and bins values from
  covergroup arguments; transition bins (19.5.1) with `[*]`, `[->]` and `[=]`
  repetition, `[]` transition arrays, `default sequence` and scalar
  transition values from covergroup arguments, resolved per instance; crosses (19.6)
  of coverpoints and variables with `binsof`/`intersect` select expressions
  and cross `ignore_bins`/`illegal_bins`, counted with the 19.11.2
  denominators (S45-D1 to S45-D16). Options at their 19.7 levels: `weight`,
  `goal`, `at_least` and `auto_bin_max` (group values are item defaults),
  `detect_overlap` warnings (S45-D17), `type_option.weight`, and
  `type_option.merge_instances` with `option.get_inst_coverage` (19.11.3,
  S45-D18); `goal`, `comment`, `cross_num_print_missing` and
  `per_instance` are stored and readable but only shape a coverage report,
  which llg does not write ([known issues](known_issues.md#functional-coverage-limits-sim-044-sim-045)). `get_coverage()` (type, per elaborated declaration, S44-D1),
  `get_inst_coverage()` (whatever `per_instance` is, S46-D18), `start()`, `stop()`, `set_inst_name()` (no report)
  and `$get_coverage()` follow 19.11; the two-argument forms of 19.8 assign
  the covered and total bins (S46-D7). Options are read through an
  instance, coverpoint, cross or type name and written procedurally where
  19.7 allows it (writes of definition-only options are compile errors,
  except a procedural `option.auto_bin_max` write statement, which is
  ignored with a lowering warning and keeps the defined value, S46-D16).
  An option value out of range (weight below 0, goal outside 0 to 100,
  at_least below 0, auto_bin_max below 1, cross_num_print_missing below 0
  in the definition; a negative cross_num_print_missing write is ignored with
  a warning, S46-D17) is a located run-time error that
  ends the run, final procedures included, at construction, at a procedural
  write and under a static initializer; a constant `type_option` out of
  range is a compile error; an X or Z option value is 0 (S45-D20).
  `option.name` defaults to a unique `<scope>.<group>#<k>` (S46-D1).
  `$set_coverage_db_name` saves every covergroup's coverage at the end of the
  run, after `final` procedures, to a versioned, checksummed, host-independent
  llg database, with the type options in effect; `$load_coverage_db` adds a
  saved run to type coverage, joining the live instance of the same name
  (S46-D2), and keeps the run's own type options (S46-D15); databases of the
  previous format version still load. A missing, corrupt or foreign
  database (other covergroups, bins or options layout) is a located run-time
  error that changes nothing (S46-D3). Instances outlive their last handle
  (S44-D3). Value counters are dense up to 4096 bins and sparse beyond, and
  crosses keep only the products hit, so a sample costs the bins it hits, not
  the bins defined. Rejected with located diagnostics: coverpoints over 128
  bits; block events on subroutines without a body; 1800-2012 forms (`with`
  filters, set expressions); and the limits in
  [known issues](known_issues.md#functional-coverage-limits-sim-044-sim-045).
  `cover` assertions and waveform/VPI observation are separate capabilities.
  SV 19 **[SV-2005]**.
- 🟨 **Coverage control API** (SIM-046) — `$coverage_control`,
  `$coverage_get_max`, `$coverage_get`, `$coverage_merge` and
  `$coverage_save` (SV 40.3.2) with the `SV_COV_*` constants and statuses of
  Tables 40-1 and 40-2, for **assertion coverage** only: every concurrent
  `assert`/`assume`/`cover property`, `cover sequence` and immediate or
  deferred assertion statement instance is an item with the 40.5.3 counters
  (attempts, successes, vacuous successes, failures, disabled and killed
  attempts, S46-D8, S46-D9). Scopes are an instance (`SV_COV_MODULE` or
  `SV_COV_HIER`), `$root` or a module definition name (S46-D6); an item is
  covered by a nonvacuous success, for a cover a hit (S46-D4, S38-D10);
  `$coverage_save` and `$coverage_merge` write and add an llg database whose
  item table must match (S46-D11). VPI reaches the same data: assertion handles from
  `vpi_iterate(vpiAssertion, ...)` and `vpi_handle_by_name`, their 40.5.3
  counter properties, `vpi_get(vpiAssertCoverage, instance)` and
  `vpi_control(vpiCoverageStart/Stop/Reset/Check/Merge/Save)` (S46-D10), with
  the constants in the shipped `sv_vpi_user.h`. **FSM state coverage**
  (ADV-017): FSMs declared with the 40.4 pragmas (block or one-line
  comments; a signal, part-select or concatenation state vector of up to 64
  bits; next-state signals; `parameter`/`localparam` states) count state
  visits and transitions from the state vector's writes, with
  `SV_COV_FSM_STATE` in every `$coverage_*` function and the database, and
  the 40.5.3 objects `vpiFsm`, `vpiFsmStates`, `vpiFsmStateExpression` with
  `vpiCovered`/`vpiCoverMax`/`vpiCoveredCount` and
  `vpi_get(vpiFsmStateCoverage, instance)` (A17-D11 to A17-D13). Malformed
  or unresolved pragmas are errors. A model without FSM pragmas, or without
  a `$coverage_*` call or VPI catalog, is generated unchanged and pays
  nothing. **Statement and toggle coverage** (S46-D13, S46-D14, A19-D46):
  every statement of an instance's procedural code and every bit of its
  packed nets and variables (generate scopes and ports included) are items,
  with `SV_COV_STATEMENT` and `SV_COV_TOGGLE` in every `$coverage_*`
  function, the database's statement and toggle sections,
  `vpi_get(vpiStatementCoverage | vpiToggleCoverage, instance)` and
  `vpiCovered`/`vpiCoverMax`/`vpiCoveredCount` on statements, nets,
  variables and bits. A design whose `$coverage_*` calls name a kind
  collects it from time 0, and so does a model built with
  `--code-coverage[=statement,toggle]` (`simulator.code_coverage`) for the
  kinds it names, without any `$coverage_*` call; a model built with
  `--vpi` or `--dpi-lib` has both available and stopped until START; any
  other model is generated unchanged. Covergroups are not
  a 40.3.1 coverage type and are reached only through the 19.8 and 19.9
  methods and tasks. SV 40 **[SV-2005]**.
- 🟨 **Constrained randomization** — `rand` and `randc` packed integral and
  enum class properties (instance and static, inherited, with virtual
  `randomize()`; `randc` up to 32 bits, S30-D18), random fixed arrays of any dimension count, dynamic arrays and
  bounded or unbounded queues of packed, enum or packed-structure elements
  with `size()` constraints solved first, associative arrays with an integral
  index type (the entries they hold, S30-D20), arrays of class handles, `rand`
  object members randomized with their parent (global constraints, null
  guards, per-object `pre_randomize`/`post_randomize`), named, external,
  `pure` and static constraint blocks with derived-class overrides,
  expressions, implication, `if`/`else`, `inside` (also over arrays),
  `foreach`, array reductions with `with`, `dist` with `:=` and `:/`,
  `solve...before`, random select indices, divisors and `**`, constraint
  functions with their 18.5.11 ordering (one call per occurrence, with loop
  indices, array elements and other objects' variables as arguments, and in
  objects reached through `rand` handles), 18.5.12 guards, `randomize() with`
  (also `with (identifier_list)`; a path in it that repeats the receiver's,
  as in `req.randomize() with { req.size == 1; }`, names the randomized
  object, [ki_uvm_run](../tests/fixtures/sim/feature_completion/ki_uvm_run/readme.md)), variable lists and `randomize(null)`,
  `std::randomize()` of variables and of fixed, dynamic and queue arrays of any scope with and without
  `with`, `rand_mode`/`constraint_mode` in every form, and `pre_randomize`/
  `post_randomize`. Values come from an in-house C11 solver: exact BDD
  counting with uniform (or dist- and order-weighted) sampling, uniform
  rejection sampling, then a CDCL search that is not uniform (S29-D10), each
  bounded by a named budget (`LLG_RAND_*`, see the
  [solver readme](../src/sim/rt/constraints/readme.md)). A failed call leaves
  every variable unchanged; infeasible constraints warn, evaluation errors and
  exhausted budgets are run-time errors (S29-D1 to S29-D10 and S30-D1 to
  S30-D20 in [lrm_decisions](lrm_decisions.md)). Nested dynamic arrays
  and the other forms in
  [known issues](known_issues.md#constrained-randomization-limits-sim-029-sim-030)
  are located errors; see
  [sim_029](../tests/fixtures/sim/feature_completion/sim_029/readme.md) and
  [sim_030](../tests/fixtures/sim/feature_completion/sim_030/readme.md).
  SV ch.18 **[SV-2005]**.
- 🟨 **Structured randomization** — `randsequence` (SV §18.17) generates
  productions with weighted rules (weights evaluated when the production is
  selected, one draw from the calling process's stream like `randcase`),
  if/else, case and repeat productions, `rand join` with its length ratio,
  `break` and `return`, typed results and implicit variables (arrays for
  repeated productions), input arguments with defaults, and code blocks that
  wait, fork or call timed tasks in any procedural context. Productions run on
  the ordinary stackless continuations: small productions are expanded in
  place, recursive or large shared ones run in a dispatch loop whose recursive
  generations keep their packed, real and string values in heap frames, with a
  located fatal error past 10000 active generations. A single rule needs no
  weight evaluation or draw; a negative weight is a located error that ends
  the run at once (X/Z weight bits read as 0); negative or unknown repeat
  counts and a join ratio outside 0.0 to 1.0 are located run-time errors
  ([adv_016](../tests/fixtures/sim/feature_completion/adv_016/readme.md),
  decisions S16-D1 to S16-D10 in [lrm_decisions](lrm_decisions.md)). A
  production that rand join names directly has one rule without if, case or
  repeat items (S16-D10). Output
  arguments, rand join of recursive or overlapping productions and recursive
  handle or array values are located errors
  ([known issues](known_issues.md#randsequence-limits-adv-016)).
  SV §18.17 **[SV-2005]**.

## Source and regression evidence

The following are representative implementation and regression entry points,
not a list of tests executed during this review. A test may be a positive case,
an explicit rejection or a product-characterization oracle. The
[test guide](../tests/readme.md) maps the larger fixture families; the feature
rows above remain the authority for scope and known gaps.

| Area | Implementation entry points | Representative regression sources |
| --- | --- | --- |
| Editions, preprocessing and frontend ownership (§§1, 11) | [Edition admission](../src/core/compile/editions.rs), [compile facade](../src/core/compile.rs), [Slang bridge](../src/wrapper/slang_c_api.cpp) | [Edition gates](../tests/sim_edition.rs), [compilation units](../tests/compilation_units.rs), [directives](../tests/sim_syn017_directive_effects.rs), [owned model](../tests/model_tests.rs) |
| Storage and lifetimes (§2) | [Collected aggregates](../src/sim/codegen/lowering/collection/aggregates.rs), [objects](../src/sim/codegen/lowering/objects/), [value runtime](../src/sim/rt/value/), [container runtime](../src/sim/rt/container/) | [Type matrix](../tests/sim_type_conformance.rs), [native datatypes](../tests/sim_data_types_next.rs), [dynamic ownership](../tests/sim_dynamic_ownership.rs) |
| Elaboration, ports and hierarchy (§3) | [Design collection](../src/sim/codegen/lowering/collection/design.rs), [ports](../src/sim/codegen/lowering/collection/ports.rs), [library mapping](../src/core/compile/library_mapping.rs), [configs](../src/core/compile/library_configs.rs) | [Elaboration](../tests/sim_syn016_elaboration.rs), [library configurations](../tests/sim_syn032_library_configs.rs), [bind](../tests/sim_syn033_structural_bind.rs) |
| Processes and timing (§§4, 6) | [Statement dispatch](../src/sim/codegen/lowering/statements/dispatch.rs), [event lowering](../src/sim/codegen/lowering/statements/events.rs), [scheduler](../src/sim/rt/scheduler/) | [Process semantics](../tests/sim_process_semantics.rs), [events](../tests/sim_events.rs), [timing/regions](../tests/sim_partial_features.rs) |
| Statements, values and expressions (§§5, 7) | [Assignments](../src/sim/codegen/lowering/statements/assignments.rs), [expressions](../src/sim/codegen/lowering/expressions/), [container streaming](../src/sim/codegen/lowering/containers/streaming.rs) | [Loops](../tests/sim_loops.rs), [stream contexts](../tests/sim_syn015_stream_contexts.rs), [tagged patterns](../tests/sim_syn024_tagged_patterns.rs), [fixed reductions](../tests/sim_fixed_array_reductions.rs) |
| Structural drivers (§8) | [Continuous processes](../src/sim/codegen/lowering/collection/processes.rs), [nets](../src/sim/codegen/lowering/collection/nets.rs), [gates/UDPs](../src/sim/codegen/lowering/collection/gates.rs), [pass switches](../src/sim/codegen/lowering/collection/switches.rs), [switch runtime](../src/sim/rt/scheduler/switches.c) | [Resolution](../tests/sim_net_resolution.rs), [port types](../tests/sim_port_net_types.rs), [UDPs](../tests/sim_udp.rs), [switches](../tests/sim_feature_completion/adv_005.rs) |
| Subroutines and callback limits (§9) | [Call contracts](../src/sim/codegen/lowering/collection/call_contracts.rs), [function bodies](../src/sim/codegen/lowering/collection/function_bodies.rs), [owned emitter](../src/sim/emit_c/owned/) | [Functions](../tests/sim_function.rs), [zero-time calls](../tests/sim_syn013_zero_time_calls.rs), [activation frames](../tests/sim_partial_features/activation_frames.rs) |
| System tasks and memory I/O (§10) | [System tasks](../src/sim/codegen/lowering/statements/system_tasks.rs), [system functions](../src/sim/codegen/lowering/expressions/system_functions.rs), [runtime](../src/sim/rt/llg_rt.c) | [File I/O](../tests/sim_file_io.rs), [memory views](../tests/sim_memory_views.rs), [memory editions](../tests/sim_memory_editions.rs), [time reporting](../tests/sim_timescale.rs) |
| Assertions, clocking and verification objects (§12) | [Immediate/deferred assertions](../src/sim/codegen/lowering/statements/assertions.rs), [concurrent assertions](../src/sim/codegen/lowering/assertions.rs), [clocking](../src/sim/codegen/lowering/clocking_context.rs), [class collection](../src/sim/codegen/lowering/collection/classes.rs) | [Concurrent assertions](../tests/sim_concurrent_assertions.rs), [deferred assertions](../tests/sim_partial_features/assertions.rs), [clocking](../tests/sim_partial_features/clocking.rs), [classes](../tests/sim_classes.rs), [virtual interfaces](../tests/sim_virtual_interfaces.rs) |
| Constrained randomization (§12) | [Randomization lowering](../src/sim/codegen/lowering/randomization/), [problem IR](../src/sim/ir/randomize.rs), [constraint solver](../src/sim/rt/constraints/) | [SIM-029](../tests/sim_feature_completion/sim_029.rs) and [SIM-030 fixtures](../tests/sim_feature_completion/sim_030.rs), [solver probes](../tests/runtime_constraints.rs), [S29 and S30 decisions](../tests/sim_lrm_decisions.rs) |
| Foreign interfaces and observation (§§10, 12) | [Native access IR](../src/sim/ir/native_access.rs), [VPI runtime](../src/sim/rt/llg_vpi.c), [waveforms](../src/sim/rt/llg_wave.c) | [DPI](../tests/sim_dpi.rs), [VPI](../tests/sim_vpi.rs), [waveforms](../tests/sim_waveform.rs) |
| Executable validation and cross-feature boundaries | [Semantic coverage](../src/sim/semantic.rs), [IR validation](../src/sim/ir/validate.rs), [whole-model emission](../src/sim/emit_c.rs) | [Optimizer comparison](../tests/sim_opt_differential.rs), [integrated profile](../tests/sim_syn039_acceptance.rs), [Q02 characterization](../tests/sim_undefined_behavior.rs) |

Source support must survive the **whole-model ownership emitter**, not only
frontend/lowering checks. Unsupported owned callbacks, captures, queued writes
or native layouts can still reject a combination of otherwise implemented
features. Such rejection must not be counted as complete support because
lowering accepts the combination.
