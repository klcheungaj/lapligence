# simb-owners: no scope work where nothing is owned

A combinational member function, and any plain frame, takes its value-scope
base mark only when code in it registers an owner; a plain frame keeps up to
eight evaluator temporaries in a zeroed C array, destroyed at each of its
exits, instead of a heap scope
([evaluation](../../../../../src/sim/emit_c/evaluation.md#value-scope-regions)).
These sources run members and functions with and without owners and leave
wide temporaries behind on early exits. Every `.out` file is the output of an
industry-standard simulator on the same source. Positive sources run through
the public CLI in both optimizer modes, with and without `--vpi`
([suite](../../../../sim_feature_completion/ki_simb_owners.rs)). Line numbers
refer to `docs/specification/SystemVerilog-1800-2009.txt`.

## `members.sv`: members with and without owners

A narrow continuous assignment registers nothing; one continuous assignment
calls a function with a 128-bit local (`widen`, a combinational member whose
callee registers and ends that local) and another a function with a 128-bit
and a string local; an `always_comb` calls a function with a loop; one
`always_comb` block holds an automatic string and another a 128-bit local.
Four stimulus steps change the inputs, and every result settles.

- 10.3.2 L12819-12821: "Assignments on nets or variables shall be continuous
  and automatic. In other words, whenever an operand in the right-hand
  expression changes value, the whole right-hand side shall be evaluated."
- 9.2.2.2 L11168-11170: "The always_comb procedure provides functionality that
  is different from the general purpose always procedure: There is an inferred
  sensitivity list that includes the expressions defined in 9.2.2.2.1."
- 6.21 L6901-6902: "Variables declared in an automatic task, function, or
  block are local in scope, default to the lifetime of the call or block and
  are initialized on each entry to the call or block".

## `temporaries.sv`: temporaries left by early exits

Functions evaluate 8-, 65-, 100- and 200-bit expressions with one or many
temporaries live at once; one returns from inside a loop, another disables
the named block around its loop with a wide accumulator, and a concurrent
assertion's evaluator calls the function with many temporaries at every
clock edge.

- 13.4.1 L18809-18810: "The return statement shall override any value
  assigned to the function name. When the return statement is used, nonvoid
  functions shall specify an expression with the return."
- 9.6.2 L12387-12388: "The disable statement shall terminate the activity of
  a task or a named block. Execution shall resume at the statement following
  the block or following the task-enabling statement."

## `member_loop.sv`: a member loop at the zero-delay limit

An `always_comb` and a continuous assignment feed each other until the value
reaches 50, so the members settle at time 1 after a fixed number of
evaluations, each one pass of the zero-delay limit (`LLG_ZERO_LOOP_LIMIT`,
an llg setting: the suite checks the pass at which the loop stops, not
reference output). The combinational loop is the point of the source, so its
lint error is listed in `../../lint/expected_errors.tsv`.

- 9.2.2.1 L11135-11136: "If an always procedure has no control for
  simulation time to advance, it will create a simulation deadlock
  condition." The text sets no bound on zero-delay iterations; the limit and
  its count are llg's.
