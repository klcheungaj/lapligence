# simb-desc-arrays: fixed arrays of values stored on use

Fixtures of the simb-desc-arrays task: a fixed unpacked array whose elements
are strings, class handles, events, chandles, records of them, queues,
dynamic or associative arrays (a module variable, a class property or an
automatic variable) keeps its elements in pages that exist once an element
is written, above `LLG_VALUE_DENSE_CELLS` (4096) elements
(`src/sim/rt/container/value_cells.c`); unwritten elements read the default
of the element type ([suite](../../../../sim_feature_completion/ki_simb_desc_arrays.rs)).
Line numbers refer to `docs/specification/SystemVerilog-1800-2009.txt`.

`small_kinds.out`, `large_kinds.out` and `vpi_cells.out` are the output of a
trusted commercial simulator on the same source. That simulator rejects
memories of 2 GB or more and stops with an internal error on an ambiguous
condition between unpacked arrays (`merge_kinds.sv`), so `huge_kinds.out`
and `merge_kinds.out` follow from the clauses below.

- 7.4.2 L8084-8085: "Implementations may limit the maximum size of an array,
  but they shall allow at least 16 777 216 (224) elements."
- 6.8 L5307: "Table 6-7 contains the default values for variables if no
  initializer is specified." Table 6-7 (L5309-5327) gives `"" (empty
  string)` for string, `new event` for event and `null` for class and
  chandle.
- 7.5 L8245-8246: "The default size of an uninitialized dynamic array is
  zero."; 7.10 L9019-9020: "If an initial value is not provided in the
  declaration, the queue variable is initialized to the empty queue."
- 7.4.3 L8091-8095: reading and writing the array, an element, and
  "Equality operations on the array or slice of the array, e.g., A==B".
- 7.6 L8436-8437: "Assignment shall be done by assigning each element of the
  source array to the corresponding element of the target array."
- 11.4.11 L15211-15216: for aggregate expressions and an ambiguous
  condition, "their results shall be combined element by element. If the
  elements match, the element is returned. If they do not match, then the
  default-uninitialized value for that element's type shall be returned."

## `small_kinds.sv`: every kind through every consumer, dense and stored on use

Arrays of four to six elements of strings (one and two dimensions), class
handles, queues, dynamic arrays, associative arrays and records: element
reads and writes, `%p`, `foreach`, `$size`, whole copies and `==`/`!=`,
`inside`, `reverse`, `sort`, `rsort`, `find`, `unique`, `find_index`,
`default:`, indexed and positional patterns, row copies and row patterns,
`ref` arguments to a string and a queue element, and nonblocking writes to
an element, a row and a whole array of handles (that simulator rejects
nonblocking writes to strings). The suite runs it with the default runtime
(dense below the limit) and with `-DLLG_VALUE_DENSE_CELLS=0` in
`LLG_CFLAGS`, which stores every element on use.

## `large_kinds.sv`: 5000 elements, stored on use by default

The same consumers on arrays of 5000 elements as module variables, class
properties (strings, queues, events) and automatic variables, also with
`--vpi`. Each element of an event array is its own event (`o.ev[1] !=
o.ev[2]`), and a wait on one element wakes on its trigger.

## `merge_kinds.sv`: ambiguous condition between whole arrays

`sel ? a : b` with `sel` X, between arrays of 6 and of 5000 strings: the
result keeps `"same"` where both operands hold it and the empty string
where they differ (11.4.11), and replaces every element of the target
(`lc[20]` was `"old"`). Run dense and stored on use.

## `huge_kinds.sv`: 2^32 elements with a few written

Arrays of 2^32 strings, queues, dynamic arrays, associative arrays and
records of two strings, 2^28 class handles, a class property and an
automatic array of 2^31 - 1 strings (the most a VPI frame numbers): element
reads and writes, `$size`, a whole copy and `==`, `inside`, a row copy of
2^30 elements, a `ref` argument, a nonblocking write. Written elements read
back, unwritten ones read `""`, `null`, an empty queue, a dynamic array of
size 0 and an associative array with no entries (Table 6-7, 7.5, 7.10). The
run must store only the written elements: allocated whole, the arrays would
need about 160 GiB per array of 2^32 elements and the run would fail with
`SIM-031`. Run with and without `--vpi`.

## `vpi_cells.sv`: VPI on an array stored on use

`vpi_cells.c` reads `vpiSize`, reads and writes elements by
`vpi_handle_by_index` and iterates every element of an array of 5000 strings
(stored on use) and of four (dense); the design then reads the elements the
application wrote.

## `neg_lazy_method.sv`: the array method limit

`sort` on an array of 2^25 strings stops generation with `CODEGEN-005`: an
ordering or locator method visits every element, so arrays stored on use
keep the array method limit of fixed arrays (`LLG_MAX_ARRAY_METHOD_CELLS`).

## Invalid rows, stored on use

The suite also runs `../sim_007/native_multidim_invalid.sv` with every
element stored on use: a row copy from and a row pattern into an invalid
row of a two-dimensional array read the default and write nothing
(7.4.6 L8235-8237), as with dense elements. The lazy range copy took the
negative start of an invalid row as a partial row before.
