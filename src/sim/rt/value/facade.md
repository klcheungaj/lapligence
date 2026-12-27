# Packed-value facade contract

Feature code includes `llg_value.h` and uses `sv4_t`, the unchanged operation
signatures and the neutral bridge below. The [ownership guide](ownership.md)
owns scheduler/container release boundaries. Descriptor fields are private by
contract, even though C needs their definition to embed addressable cells.

## Production layout and staged selection

The live legacy implementation in `value/` is the differential reference,
alongside independent Python integer oracles and exhaustive small truth tables.

The compact implementation lives in `src/sim/rt/value_gmp/`. G1 supplies storage,
the V01 neutral bridge, core arithmetic/logic/comparison/mux, and V05/S1–S3.
V05/S4–S9 add selections, captured plans, packed reference reads, streams,
concatenation, replication, array conditionals, net/strength/UDP/enum, real/time
and formatting/index adapters. [The checklist](../value_gmp/facade_audit.md)
records the integrated surface. Standalone probes use
`tests/runtime_value_storage/compact_value.cmake`; generated sources select it
experimentally through `ValueConfig`, with portable kernels or optional GMP.
`llg_value.h` includes exactly one of `value/backend.h` and
`value_gmp/backend.h`, followed by the neutral `value/bridge.h`;
the selector must accept only literal tokens `0` and `1`, default to `0`, and
reject every other token. Owner-free reference/selection types, callbacks and
enums stay available through the facade. Packed-dependent `llg_ref_*` helpers
use the backend prefix; the scalar `llg_real_to_bool` may remain shared.

The standalone header defines `llg_gmp_sv4_t` and `llg_gmp_sv4_*` operations.
Defining `LLG_SV4_GMP_PUBLIC_NAMES` before including `value_gmp/backend.h` maps
`sv4_t`, implemented `sv4_*` operations, and `llg_sv4_*` accessors directly to
those names. Small operations are `static inline`; wide paths call prefixed
out-of-line implementation symbols. All currently emitted operations are
implemented; unavailable additions must fail at compile/link time without legacy
fallback. A differential executable may link both
libraries, but a generated model must select exactly one descriptor ABI.

`LLG_SV4_GMP_KERNELS=0/1` is an independent compile-time choice inside the compact
backend. It changes wide mul/div/mod/pow and thresholded decimal conversion kernels.
All other operations use plain C word loops. `<gmp.h>` appears only in
`value_gmp/kernels.c`; GMP must use
64-bit nail-free limbs. Limbs of the same C type as `uint64_t` are passed
directly; a distinct 64-bit type (macOS) is copied through limb scratch, never
aliased. Portable kernels require no
GMP headers or library. The multiplication full-product threshold is the named
`LLG_SV4_MUL_FULL_THRESHOLD` (128 words by default, about 8192 bits). Below it,
the result receives only its low words, with no separate scratch allocation.
Above it, the result allocation includes a temporary product tail, which is
removed before returning. Mixed-width add/sub allocate only the result.

The compact descriptor uses value ABI **5** and is the only production
backend, always with GMP kernels. The legacy descriptor keeps value ABI **4** as
a development reference. Emission and build callers pass the same
`ValueConfig` (default compact/GMP); the driver selects a reference only through
`LLG_DEV_VALUE_BACKEND=legacy|compact` and `LLG_DEV_COMPACT_KERNELS=portable|gmp`.
GMP kernels use the bundled `vendor/gmp` subset, or an explicit `GMP_ROOT` with
matching headers/library, verified 64-bit nail-free limbs and mpn APIs.
Legacy/portable builds never inspect GMP inputs. Generated guards record backend,
kernel and ABI; `llg_value_build.h` records the GMP content fingerprint and names
the required link symbol. Source exports carry only the selected backend.
Runtime keys include these choices, selected sources, compiler/target and flags;
ready markers must match the entry key. Foreign C clients built against the value
facade must call `llg_value_require_abi()` before exchanging descriptors with a
runtime; generated `llg_model_start` does this automatically. Configuration alone is not ABI
support. Regenerate model and runtime together; never cast a descriptor across
backends. There is no per-value backend tag, virtual/function table, TLS/global
scratch, backend branch inside an operation, or operation-level fallback.
Inline/wide and B-present checks are representation checks within GMP.

Every operation the headers declare is compared between the backends:
`tests/runtime_value_storage/facade_comparisons.tsv` names, for each one, the test
that gives legacy and compact the same input and compares the results, and
`scripts/check_value_comparisons.py` (run by `runtime_value_facade`) rejects an
operation without a row. A new operation therefore needs a line in
`facade_compare_bridge.c` and a row before it can land. The two backends differ
only where this contract says so: value ABI number, `sv4_bytes` accounting, descriptor
size (`ValueBackend::descriptor_bytes()`) and the link guard symbol.

`value/narrow.h` (included by `llg_value.h` for both backends) holds the
native forms of the operators on operands of at most 64 bits that generated
models use when no operand has an X or Z bit: the leaf accessors
`LLG_NV_A`/`LLG_NV_B`, `llg_nv_slice_a`/`_b` and `llg_nv_put`, defined on the
selected representation, and operator macros on plain `uint64_t` words. The
exact routines stay the definition of every operation: a model takes the
native expression only behind a test of every operand's unknown plane and
descriptor shape, and
`narrow_differential_probe.c` (`facade_compare_narrow_*`) compares each macro
with its exact routine at widths 1 to 64 on the legacy backend and both
compact kernels. Its `LLG_NX_*` forms compute both planes of a result for
operands with X or Z, which only models of the compact backend use
(`emit_c/owned/narrow/xforms.rs`); the probe compares each with its routine
on every pair of bit values at every width and sign, in its general form and
in the shorter one for operands without Z. `value/class.h` (included before it) names the value
classes of `emit_c::owned::value_class` and holds the kernels that move a
narrow value as its two VPI words (A = value or X, B = X or Z): the leaf
accessors, `llg_nv_store_words` (into a descriptor that keeps its static
shape), `llg_nv_put4`, `llg_nv_descriptor` and the index conversions
`llg_nv_index_i64`/`llg_nv_index`; the probe checks them against the exact
routines with X and Z. `value/words.h` holds the word kernels of wide values
(65 to `LLG_CLASS_WIDE_MAX_BITS` bits): plain loops over A words that the
compact library, the scheduler and wide trees in generated code share, so
each word rule is written once; `wide_differential_probe.c`
(`facade_compare_wide_*`) compares them with the exact routines at 65 to
4096 bits on every backend. They are value-layer code, not operations of the facade
list: `facade_comparisons.tsv` compares the exact routines between the
backends, and the probe ties each macro to them.

On the compact descriptor every writer of a value of at most 64 bits
(`llg_nv_put`, `llg_nv_put_x`, `llg_nv_copy`, the move, replace and destroy
behind every destination form) stores it through `llg_gmp_sv4_put`
(`value_gmp/backend.h`): the two words as one 16-byte store and width plus
sign as one 8-byte store (`LLG_STORE_WORDS`, `LLG_LITTLE_ENDIAN` in
`llg_compiler.h`). The hot readers (`llg_nv_same`, `llg_nv_copy`) load each
word on its own (`LLG_WORD_APART`). A load is then always contained in one
earlier store, so the processor forwards it instead of waiting for several
younger stores to retire (a store-forwarding stall): a 16-byte copy of words
written by two 8-byte stores, or an 8-byte read of a shape written as a
4-byte and a 1-byte field. The probe checks every
writer and the compare at widths 1 to 64, signed, with X and Z, over
destinations that held a known, unknown, other-shaped or no value.

## Width, sign and language behavior

The frontend and IR determine context widths and signedness. A value records
its actual width below the exclusive `LLG_SUPPORTED_WIDTH_LIMIT` (`1 << 20`).
Width zero is an allocation-free internal empty value; constructors and
resize/cast accept it. This does not admit a zero-width HDL declaration;
declaration/selection shape validation remains the frontend or owning API's job.
Unused high bits of the final word are zero. Sign is boolean metadata; a
nonzero requested sign means signed. The bridge setter normalizes it to 0/1.

* `sv4_resize(v, w, s)` narrows by truncating high bits; widening extends the
  source MSB state when the **requested** `s` is nonzero, otherwise with zero.
  This applies even to an unsigned source. The result carries `s`.
* `sv4_cast(v, w, s)` truncates similarly, but widening extends the source MSB
  state when the **source** is signed, otherwise with zero. The result carries
  the requested `s`, independently of extension. An unsigned `8'h80` cast to
  signed 65 bits is positive 128; requested-sign resize to signed 65 bits
  extends ones. A signed `8'h80` cast to unsigned 65 bits extends ones.
* X and Z sign bits extend as X and Z respectively. Equal-width conversions
  also return independent owners. Two-state conversion preserves width/sign
  and known bits, clears X/Z positions to zero, and returns a new owner.
* Arithmetic and bitwise binary operations use maximum operand width and are
  signed only if both operands are signed. Arithmetic containing X/Z is all X.
  Known zero dominates AND; known one dominates OR. Logical truth can be true
  despite unknown other bits; logical equality can be false on a known mismatch.
  Case equality compares X and Z literally. Ambiguous integral mux keeps equal
  known bits; Z/Z merges to X. A known-arm mux preserves Z.
* `sv4_same` compares zero-padded legacy-plane words and deliberately ignores
  width and sign. For canonical payloads this compares stored states.
  Shape-sensitive users must compare neutral width/sign separately.
  Use logical/case comparison for HDL semantics, never descriptor byte equality.

Division truncates the quotient toward zero, remainder has the dividend sign,
zero divisor yields X, and minimum signed value divided by -1 wraps modulo
width. Shifts retain the left operand's width/sign, interpret counts as unsigned
regardless of count sign, and check X/Z and all high count words before narrowing.
Logical shifts and arithmetic left shift fill zero; signed arithmetic right shift
repeats the MSB state, including X/Z. Oversized counts fill the entire result.
Reductions honor controlling known bits; countones and onehot ignore X/Z.
Casez/casex helpers zero-extend inputs, with case-expression normalization left
to the caller. Casez ignores Z on either side; casex ignores X/Z on either side.
Wildcard equality ignores X/Z only on the right and otherwise uses the binary
width/sign rules. Inclusive range membership combines pairwise >= and <= with
four-state AND. All of these operations return independent owners.
Strengths, net modes, driver identity, scheduling and two-state declaration
policy belong to containing objects, not the packed numeric descriptor. A
currently known four-state variable must still accept a later X/Z write.

## Four-state encodings and boundaries

The table describes canonical payloads. All word formats below are
least-significant-word first. Public bridge words
are always 64 bits, independent of host endian, `long` size or GMP limb width.
Foreign 32-bit vector words must split/join each 64-bit word with shifts, never
reinterpret `mp_limb_t*` or assume a foreign vector has the same layout.

| State | sv4 API code | legacy `(bits,x,z)` | GMP `(A,B)` | Rust `(unknown,value)` | DPI scalar | VPI/DPI vector `(aval,bval)` |
| --- | --- | --- | --- | --- | --- | --- |
| 0 | 0 | (0,0,0) | (0,0) | (0,0) | 0 | (0,0) |
| 1 | 1 | (1,0,0) | (1,0) | (0,1) | 1 | (1,0) |
| X | 2 | (0,1,0) | (1,1) | (1,0) | 3 | (1,1) |
| Z | 3 | (0,0,1) | (0,1) | (1,1) | 2 | (0,1) |

Legacy live planes require disjoint X/Z and zero top padding. Constructors
`sv4_from_limbs`/`sv4_from_masks` historically copy otherwise irrelevant bits
under unknown masks; callers should supply canonical masks. New bridge imports
canonicalize them and give X priority if X/Z overlap. Legacy constructors
retain this historical behavior. Compact constructors
canonicalize unknown positions and give X priority on overlap; noncanonical
legacy payloads are outside cross-backend parity. Neutral imports canonicalize
in both backends.

GMP stores `bits=A&~B`, `x=A&B`, `z=~A&B`; import is
`A=(bits&~(x|z))|x`, `B=x|z`. Widths 1..64 use inline words; wider storage uses
exact-width `uint64_t` arrays. B is present exactly while there is at least one
X/Z bit and is dropped automatically after results/writes become known. Known
wide payloads use `8*ceil(width/64)` bytes; X/Z payloads use twice that. There is
no retained-zero-B state or public compaction API. Payload state does not alter
the HDL declaration type.

Rust `core::value::ValueData::Vector` stores `value_words` V and
`unknown_words` U: legacy `bits=V&~U`, `x=U&~V`, `z=U&V`; GMP `A=V^U`, `B=U`.
Conversely `U=x|z`, `V=bits|z` (canonical legacy), or `U=B`, `V=A^B` (GMP).
Validate width, exact word count and top padding at serialization/import
boundaries. Source spelling/radix strings and `ScalarValue::DontCare` retain
their frontend meaning; wildcard masks are not a fifth stored sv4 state.

VPI and DPI vectors use `aval=bits|x`, `bval=x|z`;
import uses `bits=aval&~bval`, `x=aval&bval`, `z=~aval&bval`.
Vector encoding matches internal GMP A/B logically, but not its memory layout.
DPI scalar codes reverse sv4's X/Z codes: use `llg_sv4_state_to_dpi` and
`llg_sv4_state_from_dpi`, with input codes restricted to 0..3.

## Borrowing, mutation, ownership and identity

Every packed by-value argument and `const sv4_t*` input borrows only for the
synchronous call, unless the operation explicitly consumes it. Every returned
`sv4_t` owns independent storage, including identity, clone, same-width cast,
resize, known-arm mux, reference reads and container reads. This rule also
holds for inline values: mutation of a result must never mutate an input.

| Operation | Contract and supported aliasing |
| --- | --- |
| Constructors, `SV4_C/S/X/Z/INIT` | Fresh owner. Raw input arrays borrow for the call. Legacy macros are runtime constructors. Compact macros inline without allocation at <=64 bits; `SV4_LITERAL(bits,x,z,width,sign)` / `LLG_GMP_SV4_LITERAL` additionally support static <=64-bit initialization. `SV4_EMPTY` initializes empty cells. |
| `sv4_clone` | Deep independent copy; input remains live. |
| `sv4_copy`, `sv4_assign` | Replace an initialized destination with a deep copy. Exact self-copy/self-assignment is supported. Allocate before releasing old storage. |
| `sv4_move` | Release destination, transfer ownership, reset source to empty. Exact self-move is a no-op. |
| `sv4_replace` | Consume a fresh returned owner. Named owners use move so the old descriptor is reset. Do not rely on legacy's incidental self-borrow/pointer-equality optimization. |
| `sv4_destroy`, `sv4_destroy_array` | Release owners and reset to empty; repeated destruction of an empty owner is safe. |
| Existing selected writes | Borrow RHS; snapshot exact/overlapping selected aliases before modifying the target. |
| Neutral setters/imports | Mutate only an initialized owner, keep width/address/sign, publish no scheduler notifications. Inputs are scalar copies or external buffers, never private payload aliases. |
| `sv4_add_into`, `sv4_sub_into`, `sv4_mul_into` | Borrow by-value operands; replace an initialized destination with the independent arithmetic result. Exact destination/operand aliases, including both operands, are supported. Same result width/sign/X behavior as the returning operation. No scheduler publication or caller scratch. Added by EMIT-1; implemented in both backends. |
| `sv4_<op>_to` destination forms (`value/destinations.h`) | `sv4_<op>_to(dst, operands..., scalars...)` equals `sv4_replace(dst, sv4_<op>(*operands..., scalars...))`: packed operands are borrowed by `const sv4_t*`, dst is an initialized owner and may alias any operand. Generated code uses only these forms (plus `sv4_copy` for clones), so no returned or by-value descriptor needs a per-call-site stack temporary. `value/destinations.c` composes the selected backend's public operations, so both backends share one exact definition; add/sub/mul forward to their `_into` reuse paths. Additive: value ABI 4/5 unchanged. |
| `sv4_to_bool_at`, `sv4_is_unknown_at`, `sv4_to_real_at`, `sv4_select_plan_step_at` (`value/destinations.h`) | Equal the by-value operation on `*v`; the operand is borrowed by `const sv4_t*`. Generated code tests, converts and steps selection plans through these, since AArch64 and Win64 pass a by-value descriptor through a caller copy per call site. |

Plain struct assignment is permitted only as a synchronous transient borrow or
an explicit transfer with the previous owner reset. A borrow must not be
destroyed, retained across source mutation, or used after move/replace/destroy.
Neither inline copies nor wide pointers make retained borrows safe.
Partially overlapping fabricated owners are unsupported. All deep reads return
owners; no implicit reference counting or arena lifetime excuses a leaked copy.

Cell identity is the address of the containing initialized descriptor or the
existing stable reference/container cell identity, **never** the payload pointer.
Replacement, promotion and automatic B removal can relocate payloads. Queued NBA, force,
clocking, history, monitor, VPI and waveform users must capture independent values
and retain their destination cell through existing scope/pin rules. Do not move
the cell itself while a descriptor/reference retains its address. Scope unwind
and publication obligations remain in the ownership guide.

## Neutral bridge for feature agents

Legacy implementations are `static inline`; shape queries and in-range plane
loads reduce to the original field operations. No backend dispatch is involved.
The compact header provides equivalent inline small paths and prefixed wide
implementations, including bulk A/B imports/exports. Both bridges are tested
standalone; later V06 additions are separate from this V01 surface.

| API | Use and limits |
| --- | --- |
| `llg_sv4_width`, `llg_sv4_signed`, `llg_sv4_words` | Shape/sign and ceil(width/64) word count. Do not assume descriptor size. |
| `llg_sv4_set_signed` | Metadata-only boolean sign update; no extension/coercion. Use cast/resize for value conversion. |
| `llg_sv4_state`, `llg_sv4_set_state` | 0/1/2=X/3=Z; out-of-range read is X, write is a no-op. Setter state must be 0..3. |
| `llg_sv4_word`, `llg_sv4_set_word` | Read one `LLG_SV4_BITS/X/Z` plane; plane must be one of these constants. Write all three scalar masks together. Out-of-range reads zero/write no-op; top padding masked, unknown positions canonicalized. |
| `llg_sv4_vpi_word`, `llg_sv4_set_vpi_word` | Read/write copied 64-bit `llg_sv4_vpi_word_t {aval,bval}`. |
| `llg_sv4_export_words`, `llg_sv4_import_words` | Copy ranges of `llg_sv4_word_t {bits,x,z}`, starting at word index `first`. |
| `llg_sv4_export_vpi_words`, `llg_sv4_import_vpi_words` | Equivalent ranges in VPI/DPI vector encoding. |
| `llg_sv4_has_x`, `llg_sv4_has_z`, existing `sv4_is_unknown` | Presence tests for X, Z, or either. |
| `llg_sv4_state_to_dpi`, `llg_sv4_state_from_dpi` | Scalar code conversion only; validate foreign codes first. |

Range exports write all `count` entries, padding beyond width with zero. Imports
ignore entries beyond width and preserve untouched words. Overflowing `first`
does not wrap into valid storage. A zero count permits NULL buffers; nonzero
counts require appropriately sized external arrays. `llg_sv4_word_range` is an
implementation helper for clipping, not a retained view. Callers supply bounded
counts. The bridge does not notify, resolve strengths, enforce destination
two-state policy, or resize a cell.

### How feature agents use values

Initialize cells with `SV4_EMPTY`, construct or clone inputs, query shape/state
through the bridge, and mutate through setters or existing selection operations.
Use external word copies for scanners, formatters, waveforms and foreign vector
adapters. Convert assignment with source-sign cast, then apply two-state coercion
when the **destination declaration** requires it. Install the result with move
or replace in temporary/contained owners. For a signal write, pass the prepared
owner to the existing scheduler write API so it captures the old value, installs
the new value and publishes together. Do not modify the signal before that call.
Its packed input borrows; release it after the call, or register its owner in a
scope if publication can cancel or exit through a callback.

Do not access `sv4_t`'s `.bits/.x/.z/.width/.is_signed` outside backend code, take writable
plane pointers, fabricate borrowed descriptors over arrays, use encoded-byte
equality, or embed numeric `sizeof(sv4_t)`/frame-offset constants. Ordinary C
`sizeof`/`_Alignof` of the selected type is allowed in native layout code; emitted
frame metadata follows the selected descriptor and asserts its 64-bit-host layout. V06 migrates representation
consumers; V05 implements operation families; V08 audits retained owner graphs
([audit](../value_gmp/facade_audit.md)). Native runtime probes follow the same
rule, so they build and run with either backend. Keep new feature work on legacy
through these APIs while those tasks proceed.

### Arithmetic destinations added by EMIT-1 (implemented in both backends)

The additive arithmetic destination family leaves descriptor/value ABI 4 unchanged.
Legacy add/sub reuse a destination payload when all widths match; sign comes from
both operands. X/Z inputs fill the result with X after inspecting both inputs.
Multiplication reuses matching storage only for a destination independent of both
known operands; exact aliases and mismatched widths use a fresh result before
replacement. These storage choices are backend details, not client guarantees.
Clients may destroy operands after the call, and must never use a consumed aliased
borrow afterwards.

Compact <=64-bit destinations use inline results, including exact aliases. Wide
add/sub reuse matching-width storage and load both input words before each
write. Known destinations with known equal-width operands allocate nothing;
X/Z results promote B only if needed, and known results remove an existing B.
Wide multiplication uses the existing kernel seam: independent matching-width
destinations reuse A, with full-product scratch only at the GMP threshold. Known
operand aliases and mismatched widths compute a fresh result before replacement.
Every published result retains exact-width canonical storage and masked padding.

V10 adds `sv4_and_into`, `sv4_or_into`, `sv4_xor_into` and `sv4_xnor_into` with
the same borrow/replace/alias contract; the `_to` bitwise forms route through
them. Legacy keeps a fresh result. Compact overwrites a live destination in
place when both operands are known and destination and operands share the
result width (a known result removes an existing B); every other case uses the
returning form. Generated statements chain operators through one temporary, so
the second and later bitwise operators of an expression reuse its payload.

### Consumer primitives added by V06

These additive legacy `static inline` operations replace consumer plane loops.
The legacy implementations never allocate; neither backend resizes, changes sign,
exposes a payload view or publishes a scheduler notification. The compact
implementations in `value_gmp/consumer_bridge.c` and `consumer_inline.h` operate
on native A/B words with implicit-zero B. Known writes and reads need no
allocation or scratch owner; actual incoming X/Z can promote B once, and removing
the last X/Z shrinks it once to preserve the canonical exact-width layout.
Ordinary shape/state queries remain inline; bulk consumers must not substitute an out-of-line call per bit.

| API | Contract |
| --- | --- |
| `llg_sv4_masked_merge(target, source, mask)` | Replace bits selected by the mask's known-one plane, preserving all other bits and target shape. Clip to the common word count; the mask must not select target padding. Inputs may exactly alias the destination. |
| `llg_sv4_masked_same(a, b, mask)`, `llg_sv4_masked_copy(target, source, mask)` | Compare/copy only mask known-one positions in the common actual-width interval. Comparison accepts NULL mask for the entire interval. Copy supports exact aliases; unlike the legacy NBA word merge, partial words clip at the shorter operand's bit width. |
| `llg_sv4_range_same(target, offset, source)` | Compare the source payload with a contiguous target interval. Caller validates that the full interval fits. Ignores sign. |
| `llg_sv4_range_copy(target, offset, source)` | Write that interval without a temporary owner. Inputs are independent owners or exact self-copy at offset zero; fabricated overlapping descriptors remain unsupported. |
| `llg_sv4_range_fill(target, low, count, state)` | Fill a clipped interval with a state in 0..3; avoid overflowing endpoints. |
| `llg_sv4_mask_remove(target, removed)` | Clear selected known-one mask bits. Both inputs are known masks; exact aliases are supported. |
| `llg_sv4_mul_add_known(value, factor, addend)`, `llg_sv4_negate_known(value)` | In-place unsigned modular arithmetic on a known payload. Factor/addend are uint32; width/sign stay fixed. Used by decimal scanners. |
| `llg_sv4_append_digit(value, count, state, digit)` | Shift and append 1..4 bits modulo width. State 0 appends known digit bits, 2/3 append X/Z. No allocation for known digits in a known destination. |
| `llg_sv4_two_state_inplace(value)`, `llg_sv4_mask_top(value)` | Clear unknown positions to zero, or clear top padding, preserving owner/shape/sign. |
| `llg_sv4_export_vpi32(value, output, count, stride)`, `llg_sv4_import_vpi32(value, input, count, stride)` | Bulk external interleaved 32-bit aval/bval records, least significant first. First two record fields are four-byte integers at offsets 0/4; stride is at least 8. Copy with memcpy, never pointer-cast foreign records to backend storage. Exports zero-pad; imports clip and preserve untouched halves. Count zero permits NULL; otherwise buffers must hold count records without size overflow. VPI asserts its record layout. |
| `llg_sv4_same_vpi_words(value, words, count)` | Compare a copied canonical A/B snapshot with zero padding, ignoring width/sign like `sv4_same`. Snapshot padding must be zero. |
| `llg_sv4_export_text(value, width, output)` | Bulk MSB-first `01xz` text with zero extension to the requested width and a trailing NUL; output holds width+1 bytes. |

`llg_sv4_plane_slice` is an internal bridge helper, not a feature API. Inline
waits keep copied A/B words and explicit shape metadata; they never fabricate an
`sv4_t` over that buffer. Publication retains its existing registered snapshots
and synchronous borrow rules. Native `sizeof`/`_Alignof` remain valid; numeric
emitter frame estimates and their selected-layout assertions are owned by V07.

Selected compact builds use native reference readers, selections/assembly and
consumer primitives. This is experimental integration, not production support.
Generated-HDL execution and independent outputs establish coverage; component
probes and successful linking alone do not.
