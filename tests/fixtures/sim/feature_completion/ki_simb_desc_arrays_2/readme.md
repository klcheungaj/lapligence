# simb-desc-arrays-2: nested fixed arrays and event arrays stored on use

Fixtures of the simb-desc-arrays-2 task: above 4,096 elements
(`LLG_DENSE_FIXED_ARRAY_CELLS`) a fixed array nested in a value (a record
member of a container element, of a class property or of an automatic
record, or a queue, dynamic or associative element) keeps its elements in
the pages of `src/sim/rt/container/value_cells.c`
(`LLG_VALUE_FIXED_CELLS`), as do packed fixed arrays that are class
properties and module or automatic event arrays; smaller arrays stay dense
([suite](../../../../sim_feature_completion/ki_simb_desc_arrays_2.rs)), also
in a model that keeps the VPI catalog, which makes element objects on
request ([ki_simb_big_arrays_3](../ki_simb_big_arrays_3/readme.md)). Line
numbers refer to
`docs/specification/SystemVerilog-1800-2009.txt`.

- `small_nested.sv`, `large_nested.sv`: the same source with 16 and 5000
  elements per array: string arrays as record members of queue and
  associative elements, of a class property and of an automatic record;
  `int` and `logic [7:0]` arrays as class properties (sum, equality, copy,
  `find_index`, `reverse`, `xor`, `or`); module and automatic event arrays
  (waits, an `or` of two elements, a `ref` event formal, an alias, `null`,
  `triggered`).
- `small_elements.sv`, `large_elements.sv`: the same source with 16 and
  5000 elements per array: fixed arrays as queue, dynamic and associative
  elements, created by a write, by `new[]` and by `push_back` of another
  element; element reads and writes, whole-element copies and equality, a
  `foreach` over the keys and `new[3](dl)`.
- `huge_nested.sv`: every form with 2^28 elements per array and a few
  written, where storage allocated whole would need 10 GiB per string
  array (40-byte values).
- `range_reads.sv`: cells of an 8192-cell array that row patterns and a row
  copy leave in pending ranges, read by `$writememh` (read back with
  `$readmemh`), a row sum, a stream with a `with` range, equality and
  `reverse`, which do not store them. With `+walk` (Linux only, under a
  256 MiB address-space limit) two uniform rows of 2^24 cells are reversed
  without storing a cell.
- `vpi_events.sv`, `vpi_events.c`: a VPI application reads the type and
  size of an event array of 5000 elements and the type and name of an
  element, and triggers it with `vpi_put_value` (decision A19-D69), in a
  model generated with `--vpi` and in one whose user system task keeps the
  catalog.

`small_nested.out`, `large_nested.out`, `small_elements.out`,
`large_elements.out` and `range_reads.out` are the output of a trusted commercial simulator on
the same source. `huge_nested.out` follows from the clauses below, since
that simulator rejects memories of 2 GB or more, and `vpi_events.out` from
decision A19-D69.

- 7.4.2 L8084-8085: "Implementations may limit the maximum size of an array,
  but they shall allow at least 16 777 216 (224) elements."
- 6.8 L5307: "Table 6-7 contains the default values for variables if no
  initializer is specified." Table 6-7 (L5309-5327) gives `"" (empty
  string)` for string, `new event` for event and X for 4-state integral
  types.
- 7.4.6 L8235-8237: "The result of reading from an array with an invalid
  index shall return the default uninitialized value for the array element
  type."
- 7.5 L8262: "The new[] constructor is used to set or change the size of
  the array and initialize its elements (see 7.5.1)."
- 7.10.2.7 L9143-9145: "function void push_back(input element_t item);" and
  "The push_back() method inserts the given element at the end of the
  queue."
- 15.5.3 L20735-20737: "The triggered event property evaluates to true if
  the given event has been triggered in the current time step and false
  otherwise."
- 15.5.5.1 L20862-20863: "When one event variable is assigned to another,
  the two become merged. Thus, executing -> on either event variable
  affects processes waiting on either event variable."
- 15.5.5.3 L20924-20926: "Event variables can be compared against other
  event variables or the special value null." with equality and
  inequality among the allowed operators.
