# simb-arrays-big: fixed arrays above 2^24 cells, container and fixed dimensions

Reduced cases, one group per item. Every `.out` file but `index64.out` and
`automatic_huge.out` is the output of an industry-standard simulator on the same source. Positive sources
run through the public CLI in both optimizer modes
([suite](../../../../sim_feature_completion/ki_simb_arrays_big.rs)). Line
numbers refer to `docs/specification/SystemVerilog-1800-2009.txt`.

## 1. Fixed arrays above 2^24 cells (C28)

A fixed array of integral cells may now have up to 2^44 cells
(`LLG_MAX_FIXED_ARRAY_CELLS`); cells are numbered in 64 bits and stored only
once written, in pages up to 2^27 cells and in a hash table above. Whole-array
operations walk runs of equal cells (`llg_fixed_runs_*`), so unwritten cells
are neither stored nor visited one by one: reductions fold a run in closed
form when the `with` map does not read the index, comparisons pair runs, and
`inside` compares each run once.

- `hashed_huge.sv`: arrays of 2^27 + 5 cells (hashed). Written cells read back
  and unwritten ones read 0 or X; the sum of the eight written cells and the
  last is 291, their XOR `f7`; a map of `item + 1` adds one per cell
  (134,218,024); the product of `item` with 0 read as 1 is 8! x 255
  (10,281,600); a whole copy compares equal until one cell changes. (No
  `'{default: v}` here: the frontend binds it with one element per cell,
  2 GB at this size.)
- `index64.sv`: a 2^33-cell array; the cells at linear positions 2^32
  (`w[65536][0]`) and 2^33 - 1 are distinct from the cells at those positions
  modulo 2^32 (`w[0][0]`, `w[65535][65535]`). The simulator that gave the
  other outputs rejects memories of 2 GB or more, so `index64.out` follows
  from the clauses: written cells read 1, unwritten ones 0.
- `automatic_huge.sv`: automatic arrays of 2^32 cells, a task's local and a
  function's input formal, number their cells in 64 bits like `index64.sv`:
  written cells read 1, unwritten ones 0, and the formal is a copy, so the
  caller's cell stays 0. The simulator that gave the other outputs rejects
  memories of 2 GB or more, so `automatic_huge.out` follows from the clauses.
  With `--vpi` the same source rejects at the formal: a VPI frame numbers the
  elements of an automatic array in 32 bits (a `PLI_INT32` `vpiSize`), a
  limit of the VPI catalog alone. `automatic_vpi_size.sv`, an automatic array
  of 2^31 - 1 elements, runs with and without `--vpi`.
- `huge_rows.sv`: patterns into rows of 2^14 cells of a 2^27-cell array and
  into a row of a three-dimensional one are built whole and stored like a
  row copy, blocking and nonblocking; folds of a row with and without the
  index, and through a row selector that selects no row (its 2^14 elements
  read the default).
- `huge_dump_scope.sv`: `$dumpvars(0, tb)` dumps every variable but the array
  above 2^24 cells (`LLG_MAX_WAVE_ARRAY_CELLS`), which a warning names.
- `neg_*.sv`: each named limit stops generation with its error: a real array
  above 2^24 cells (`LLG_MAX_EAGER_ARRAY_CELLS`, storage allocated whole),
  `sort` and a locator method on an array above 2^24 elements
  (`LLG_MAX_ARRAY_METHOD_CELLS`) and a `$dumpvars` argument naming an array
  above the waveform bound.
- `vpi_event_array_limit.sv`: an event array above 2^24 elements stops
  generation only in a model that keeps the VPI catalog
  (`LLG_MAX_EVENT_ARRAY_ELEMENTS`, `--vpi`); without the catalog its
  elements are stored on use, so it is not a `neg_*` fixture.

Clauses:

- 7.4.2 L8084-8085: "Implementations may limit the maximum size of an array,
  but they shall allow at least 16 777 216 (2^24) elements."
- 6.8 Table 6-7 (L5309-5315): unwritten 4-state cells read X, 2-state ones 0.
- 7.4.6 L8235-8237: an index out of the address bounds is invalid; a read
  returns the default value.
- 7.12.3 L9393-9396: "The values produced by evaluating this expression for
  each array element are used by the reduction method."
- 11.4.13 L15365-15368: "If an expression in the list is an unpacked array,
  its elements are traversed by descending into the array until reaching a
  singular value."
- 13.5.1 L19086-19089: "This argument passing mechanism works by copying
  each argument into the subroutine area. If the subroutine is automatic,
  then the subroutine retains a local copy of the arguments in its stack. If
  the arguments are changed within the subroutine, the changes are not
  visible outside the subroutine."
- 37.17 detail 9 (L58760): "vpiSize for a variable array shall return the
  number of variables in the array."; the diagram types it `int: vpiSize`
  (L58727), a `PLI_INT32` from `vpi_get`.
- 21.7.2.1 L38065-38066: "Strength information and memories are not dumped."

## 2. Container dimensions followed by fixed ones (C47)

- `nested_assoc_default.sv`: `'{3: ..., default: bytes_t'{8'h55, 8'h66}}` on
  `logic [7:0] dq[int][$]` and a `default:` dynamic array on a string-keyed
  array. A read of a missing key yields the default: an element, `size()`,
  the whole queue and a fold of it; `dq[4].push_back(8'h77)` on a missing
  entry creates it from the default (`55 66 77`).
- `container_fixed_selects.sv`: `qf[1][2][4]` on `logic [7:0] qf[$][3]` (a
  bit of a cell of a fixed-array element) and `afq[100][1][1]` on
  `logic [7:0] afq[int][2][$]` (an element of a queue in a fixed-array
  element), with bit, part and variable selects, read and written, and a
  byte of a packed cell of a fixed-array element of a dynamic array.

Clauses:

- 7.9.11 L8967-8968: "If a default value is specified, then reading a
  nonexistent element shall yield the specified default value, and no
  warning shall be issued."
- 7.4.5 L8146-8147: "When referenced, the packed dimensions ([3:0], [7:0])
  follow the unpacked dimensions ([1:10])."
