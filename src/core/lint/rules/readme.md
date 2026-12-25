# Lint rules

Rules read owned `Db`/`DesignModel` through `LintCtx`, with no native traversal or
I/O. `mod.rs` owns registry order, `analysis.rs` shared graph/data-flow helpers,
and rule modules their policies/diagnostics; each module's docs describe its rule.
See [shared lint](../readme.md).

## Behavior beyond the module docs

- `unused-signal` (`unused.rs`): subroutine bodies count wherever the subroutine
  is declared (the body is the Db's recorded `body`; extra scope-only `Begin`
  children of a subroutine with loops or blocks are not it), and so do formal
  defaults. A concatenation, streaming or assignment-pattern write target counts
  for each member, and a write to an unpacked element or record member counts
  for the whole object (`collect_writes_with_members`). Every index, key and
  select bound of a write target is a read (`q[i][j] = v` reads `i` and `j`). A member read or written through a virtual interface (`v.d`, `va[i].d`, a class property `kv.d`; not through a modport) counts for that member of every instance of the interface (`virtual_interface_members`), and the write reads the handle. Generate scopes (loop, if,
  case) are analysed like module scopes; an untaken generate block does not
  exist (SV 27.3), so its accesses and connections count for nothing. Signals
  connected to a black box (an instance of an unknown module,
  `black_box_connection_signals`) are skipped.
  The `default disable iff` condition a checker instance takes for
  `$inferred_disable` counts as read. A declaration initializer anywhere
  (module, generate block, `$unit`, package, class, subroutine or process
  local; `declaration_initializers`) reads the signals it names except its own
  declaration, so `int a = a;` alone leaves `a` unused; one in an untaken
  generate block reads nothing.
- `width-mismatch` (`width.rs`): a port link compares the port or port expression
  with the connected expression (`.a(n[0])` is one bit), not the whole selected
  signal. A concatenated port (`.p({a, b})`) is judged once, by its name or
  expression, against the sum of the slices its components connect. A select
  is as wide as its elaborated type: whole elements when it selects a dimension
  above the last packed one (`pk[i -: 2]` of `logic [0:3][7:0]` is 16 bits).
  A slice of an unpacked dimension (`m[1:2]` of `logic [7:0] m[4]`) has no
  packed width and is skipped; the frontend checks unpacked assignments. An
  element of an unpacked array, queue or associative array (`s = m[1]`, nested
  selects included) and a structure member or class property read as the width
  of their own packed type; rows, records, reals, strings and handles have none.
  The target must be a signal or a packed select of one, so `m[1] = w` is not
  compared: by decision, since every `mem[i] = 0` would warn.
  `comparison-width-mismatch` and `wide-index` skip element and member operands
  (`ElementWidths`). For comparisons this is a decision too: measured over the
  fixtures, comparing elements added 334 warnings, almost all of an element
  against a 32-bit literal (`m[i] == 5`).
- `multi-driver` (`multidriver.rs`): writes resolve through unpacked element
  selects (`collect_element_writes`); a bit range inside an element still counts
  as disjoint. A selector counts as constant when it is a literal or the
  frontend folded it (`Db::folded_integer`: parameters, genvars, `$clog2(W)`),
  so `assign v[K] = a;` and `assign v[K + 3 -: 2] = b;` drive disjoint bits.
  A process or continuous assignment is one driver of the longest static
  prefixes (11.5.3) of all its targets, merged: `always_ff` blocks of a
  generate loop that each write `q[g]` drive disjoint elements and are not
  reported, while two processes whose prefixes share a bit (or one writing
  through a run-time index) still are. Each assignment of a checker procedure
  drives only its constant target bits (the 17.7.1 Single Assignment Rule
  keeps them disjoint), so two checker procedures assigning different bits are
  not two drivers. A member
  array counts per variable and member path, since its node belongs to the
  record type: `a.m[i]` and `b.m[i]` are two objects. A port link to a member is
  not counted.
- `unconnected-port` (`unconnected_port.rs`): top ports are external boundaries;
  interface connections refer to actual instances, without frontend-generated
  copies.
- `undriven-signal` (`undriven.rs`): drivers also include members written
  through a virtual interface (in every instance of the interface), connected
  output/inout flow, primitive output terminals and timing-check notifiers; output, inout and
  non-`const` `ref` actuals of any call (DPI imports, tasks,
  `$sscanf`/`$fscanf`/`$fgets`/`$fread`/`$readmem*`/`$sformat` destinations,
  `std::randomize` arguments, which Slang wraps in an assignment operation) and
  the `$random` seed; assignments in expression position (`for` initializers and
  steps, compound `+=`), `++`/`--`, `foreach` and declared `for` variables,
  concatenation/streaming targets (each member), struct/union member writes (the
  owning object; through a class handle, the property the path names, such as
  `k` for `h.k.w[3]`), `rand`/`randc` properties, built-in
  `push_back`/`push_front`/`insert`/`putc`/`itoa`-family receivers, mailbox
  `get`/`peek` messages, `obj.randomize(v, ...)` arguments and both sides of
  `ref` port connections. Constraint `foreach` loop variables are never reported.
  Skipped: top-level external inputs/inouts, explicitly open child ports,
  signals connected to a black box (an instance of an unknown module),
  implicit nets, intrinsic pull/supply nets and the members that a structure or
  union type declares (a selected member counts for its variable). Input/inout actuals are read
  through the owned port `high_expr`; the direct `high` target stays for
  model/codegen consumers. Nothing in an untaken generate block reads or
  drives: its declaration initializers, processes, continuous assignments,
  primitives and instances do not exist (SV 27.3, 27.5).
- `incomplete-sensitivity-list` (`sensitivity.rs`): partial/selected writes keep
  the signal as an input; identical findings from cloned instances are
  source-deduplicated. Edge, named-event, mixed/complex, `@*`, `always_*` and
  nested timing-control forms are skipped.
- `empty-implicit-sensitivity` (`empty_sensitivity.rs`): calls and nested timing
  controls are also skipped; cloned instances are source-deduplicated.
- `duplicate-case-item` (`duplicate_case.rs`): flags every later repeated literal
  in one exact `case`; wildcard cases are skipped.
- `xz-logical-equality` (`xz_comparison.rs`): case/wildcard equality is skipped.
- `assignment-in-condition` (`assignment_condition.rs`): nested operations are
  traversed; standalone assignments and `repeat`/`case`/event expressions are
  outside the rule.
- `casex-statement` (`casex_statement.rs`): every `casex` in a process or
  function/task body; cloned instances are source-deduplicated.
- `wide-index` (`wide_index.rs`): the index of an unpacked array, queue,
  dynamic array, string or packed select, a queue slice bound, the base of an
  indexed part select, and the index arguments of queue `insert`/`delete` and
  string `getc`/`putc`/`substr`, when the self-determined width exceeds 32
  bits. Associative-array keys, constants that fit in 32 bits and unknown
  widths are skipped. A constant outside a fixed array or packed vector is
  left to `out-of-range-select`; the rule reports only the constants nothing
  else can (negative, or beyond 32 bits, on a queue, dynamic array or string,
  also as a method argument). Decision S07-D7.
