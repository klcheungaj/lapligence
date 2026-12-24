# simb-range-reads: reads of range cells store nothing

Fixtures of the simb-range-reads task: a fixed array above 4,096 cells
(`LLG_DENSE_FIXED_ARRAY_CELLS`) keeps a row pattern, a whole-array
`default:` pattern, a row copy or a copy of such an array as pending
ranges (`src/sim/rt/scheduler/fixed_arrays.c`). An element read in
generated code (an operand, a `foreach` body, a select, `inside`, an event
control) borrows the value of the uniform range that holds the cell, so
the cell is not stored; ranges are disjoint and kept in a treap, so a read
or a row write finds its range in logarithmic time
([suite](../../../../sim_feature_completion/ki_simb_range_reads.rs)). Line
numbers refer to `docs/specification/SystemVerilog-1800-2009.txt`.

- `cell_kinds.sv`: range cells of `int`, `logic [99:0]`, `bit [7:0]`,
  `byte`, packed struct, enum and `logic [64:0]` arrays, read as operands
  of an addition, an equality and `$display`, in `foreach` sums, through
  bit and part selects and member selects, by `inside`, `name()` and an
  event control that a later row pattern wakes; a row copy followed by a
  pattern over the source row, a copy of the whole array, a write of a
  range cell after reading it, a nonblocking row pattern and a
  byte-reversing stream into an array (an image range).
- `range_scale.sv`: with `+ranges`, 1,000 subarray patterns in a permuted
  order, 50,000 row patterns inside them, a pattern over a subarray and a
  subarray copy leave about 100,000 ranges; a `foreach` sum and 100,000
  element reads follow, within a 20 s bound (a run takes well under a
  second; ranges kept in a list take hours). With `+walk` (Linux: under a
  256 MiB address-space limit) a `foreach` sum and a loop of element reads
  cover two uniform rows of 2^24 cells without storing a cell. The plain
  run reads a few cells.
- `stream_sign.sv` (defect found on the way): `{<< 8 {words}}` between two
  `int` arrays above the dense limit; the reordered default and written
  cell read as unsigned values before the fix.

`cell_kinds.out`, `range_scale.out` and `stream_sign.out` are the output
of a trusted commercial simulator on the same source; so are the `+ranges`
and `+walk` lines the suite checks, which an independent evaluation of the
patterns (Python, outside the simulator) gives too.

- 10.9.1 L13666: "initial unpackedints = '{default:2}; // sets elements
  to 2"; L13685: "The default:value applies to elements or subarrays that
  are not matched by either index or type key."
- 7.6 L8436-8437: "Assignment shall be done by assigning each element of
  the source array to the corresponding element of the target array."
- 11.5 L15723: "An unpacked array element can be referenced as an
  operand."
- 12.7.3 L18183: "The foreach-loop construct specifies iteration over the
  elements of an array."
- 9.4.2 L11767-11768: "The execution of a procedural statement can be
  synchronized with a value change on a net or variable or the occurrence
  of a declared event."
- 10.4.2 L13044-13045: "The nonblocking procedural assignment allows
  assignment scheduling without blocking the procedural flow."
- 11.4.14 L15469-15470: "If the target is a data object of bit-stream
  type, the stream created by the source streaming_concatenation shall be
  implicitly cast to the type of the target."; 11.4.14.2 L15542-15543:
  "Right-to-left streaming using << shall reverse the order of blocks in
  the stream, preserving the order of bits within each block."
- For `stream_sign.sv`: 11.4.14.2 L15542-15543 (above) reorders the
  blocks, and 11.4.14 L15469-15470 casts the stream to the target type,
  here a signed `int`.
- 6.8 L5307: "Table 6-7 contains the default values for variables if no
  initializer is specified." Table 6-7 (L5309-5327) gives 'X for 4-state
  integral, '0 for 2-state integral and "base type default initial value"
  for enumeration types.
- 7.2.1 L7729: "If any data type within a packed structure is 4-state, the
  structure as a whole is treated as a 4-state vector."
- 6.19.5.6 L6407-6408: "If the given value is not a member of the
  enumeration, the name() method returns the empty string."
