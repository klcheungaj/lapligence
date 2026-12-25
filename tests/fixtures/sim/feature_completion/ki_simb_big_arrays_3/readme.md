# simb-big-arrays-3: big records as container elements

Fixtures of the simb-big-arrays-3 task
([suite](../../../../sim_feature_completion/ki_simb_big_arrays_3.rs)). Line
numbers refer to `docs/specification/SystemVerilog-1800-2009.txt`.

- `column_elements.sv`: records of the column form (all members integral,
  or holding a packed member array) as queue, dynamic and associative
  elements, with member arrays of N = 5000 cells, above the 4,096 cells of
  `LLG_DENSE_FIXED_ARRAY_CELLS`, so each member array of an element is one
  item stored on use; the suite also runs it with `-G N=20`, where each cell
  is a leaf. Elements are created from a module record, a static block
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
