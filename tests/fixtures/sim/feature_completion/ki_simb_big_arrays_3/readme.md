# simb-big-arrays-3: big records as container elements, event arrays in VPI models

Fixtures of the simb-big-arrays-3 task
([suite](../../../../sim_feature_completion/ki_simb_big_arrays_3.rs)). Line
numbers refer to `docs/specification/SystemVerilog-1800-2009.txt`.

- `column_elements.sv`: records of the column form (all members integral,
  or holding a packed member array) as queue, dynamic and associative
  elements, with member arrays of N = 5000 cells, above the 4,096 cells of
  `LLG_DENSE_FIXED_ARRAY_CELLS`, so each member array of an element is one
  item stored on use; the suite also runs it with `-G N=20`, where each cell
  is a leaf, and generates it with `-G N=4096`, where one leaf per cell
  would pass the 4,096 leaves of a record, so each member array of 16 or
  more cells is one dense item. Elements are created from a module record, a static block
  record, an automatic record and a function result (`push_back`,
  `push_front`, `insert`, element writes, `new[3](d)`, associative writes),
  read back into each, passed to a function, compared, printed with `%p`,
  searched (`find`, `find_index`), sorted, reversed, removed (`delete`,
  `pop_back`) and copied with their containers; the records include string
  and real members, a nested record and a two-dimensional member array. A
  `'{default: v}` member pattern of 5000 cells fills the member in one loop.

`column_elements.out` is the output of a trusted commercial simulator on the
same source.

- 7.2.2 L7765: "A structure can be assigned as a whole and passed to or from
  a subroutine as a whole."
- 11.2.2 L14174-14175: "Aggregate expressions can be copied in an
  assignment, through a port, or as an argument to a subroutine. Aggregate
  expressions can also be compared with equality or inequality operators."
- 7.10.2.7 L9143-9145: "function void push_back(input element_t item);" and
  "The push_back() method inserts the given element at the end of the
  queue."
- 7.12.1 L9265-9267: "Array locator methods operate on any unpacked array,
  including queues, but their return type is a queue. These locator methods
  allow searching an array for elements (or their indices) that satisfy a
  given expression."
- 7.12.2 L9348-9349: "Array ordering methods reorder the elements of any
  unpacked array (fixed or dynamically sized) except for associative
  arrays."
- 10.9.1 L13664-13666: "This can be done with the default keyword:" and
  "initial unpackedints = '{default:2}; // sets elements to 2", and
  L13706-13707: "If the type key, default key, or replication operator is
  used on an expression with side effects, the number of times that
  expression evaluates is undefined."
- 21.2.1.7 L36387-36389: "For unpacked structure data types, it shall print
  the value as an assignment pattern with named elements." and L36415: "All
  other singular data types shall print their values as they would
  unformatted."

Named event arrays: a static event array above 4,096 elements keeps its
events on use (`rt/container/value_cells.c`) also in a model that keeps the
VPI catalog, where the catalog describes the array in one row and makes an
element object when an application asks for one.

- `event_grid.sv`: a 3 x 2000 event array (stored on use) and a 2 x 4 one
  (declared events): waits on elements, triggers, an element passed to a
  `ref` formal, an element assignment that merges two elements, a wait on
  `.triggered` with run-time indices and element comparison; run with the
  default lowering, `--no-opt` and `--vpi`.
- `vpi_event_elements.sv`, `vpi_event_elements.c`: a VPI application reaches
  elements of a declared array (`sm`), of arrays stored on use (`big`,
  `grid`) and of an array of a named block (`blk.be`) by index, multiple
  index, name, relative name and scan: names, `vpiParent`, `vpiIndex`,
  `vpiArrayMember`, the waiting processes, `vpi_compare_objects`,
  out-of-range requests, value-change callbacks, `vpi_put_value` triggers
  (also of `big[5]`, merged with `big[6]`) and `vpi_get_value`, in a model
  generated with `--vpi` and in one whose user system task keeps the
  catalog.
- `vpi_event_scale.sv`: an event array of N elements under `--vpi`; the
  suite runs it and generates it at N = 4,097, 2^20 and 2^24 + 1 elements,
  whose models differ only in the spelled bound.

`event_grid.out` is the output of a trusted commercial simulator on the same
source. `vpi_event_elements.out` follows decision A19-D69, which the
clauses below support; the answers of the declared array are those a model
gave before the elements were made on request.

- 7.4.2 L8084-8085: "Implementations may limit the maximum size of an array,
  but they shall allow at least 16 777 216 (224) elements."
- 15.5.1 L20703: "Named events triggered via the -> operator unblock all
  processes currently waiting on that event."
- 15.5.3 L20735-20736: "The triggered event property evaluates to true if
  the given event has been triggered in the current time step and false
  otherwise."
- 15.5.5.1 L20862-20863: "When one event variable is assigned to another,
  the two become merged. Thus, executing -> on either event variable affects
  processes waiting on either event variable."
- 37.25 L59284-59345 (named events, named event array): a named event has
  `vpiArrayMember`, `vpiName`, `vpiFullName`, `vpi_put_value()` and
  `vpiWaitingProcesses`; a named event array has access by index
  (`vpi_handle_by_index()`, `vpi_handle_by_multi_index()`) and is the
  `vpiParent` of its named events. Detail 1 of the array: "vpi_iterate(vpiIndex,
  named_event_handle) shall return the set of indices for a named event
  within an array, starting with the index for the named event and working
  outward."
- 38.12 L62368-62369: "The string shall be placed in a temporary buffer that
  shall be used by every call to this routine. If the string is to be used
  after a subsequent call, the string should be copied to another
  location."
