# simb-class-values: narrow values by their words, same observations

Fixtures of the simb-class-values task: a narrow value (1 to 64 bits) reaches
the stores that take it by its two words instead of a descriptor, and a
narrow index is converted from its words
([suite](../../../../sim_feature_completion/ki_simb_class_values.rs)). Each
source runs through the public CLI in both optimizer modes. Line numbers
refer to `docs/specification/SystemVerilog-1800-2009.txt`.

Each `.out` is llg's output, identical before and after the change, and a
trusted commercial simulator prints the same lines. The sources start their
negative-edge loops after time 0: whether a declaration initializer of the
clock makes an edge at time 0 is not what they check.

## `class_stores.sv`: every class width, X and Z in and out

Nonblocking updates of variables of 1, 7, 8, 9, 16, 17, 32, 33, 63 and 64
bits, signed variables of 5 and 41 bits, two-state variables of 13 and 64
bits, combinational members (`always_comb`), continuous assignments to
nets, and blocking stores into block locals and task locals. The source
value is known, all X, half Z, known again and partly X/Z, so unknown bits
enter every target and leave it again. The test builds the models with
`LLG_CO_DEBUG` on every value lane: the debug checks stop the run if a
store changed a variable's width or sign, or if a value read by its words
had another shape than its type.

- 6.11.1 L5486-5490: extension by the sign of the source, and "When a
  4-state value is automatically converted to a 2-state value, any unknown
  or high-impedance bits shall be converted to zeros."

## `class_index_calls.sv`: int indices and narrow calls in a shared body

Three instances of one module (two with the same parameter) run a `for` loop
with an `int` index that updates every cell of an array of 8-bit cells, call
functions with narrow signed and unsigned arguments and results, and read
the array with indices from -1 to 8 and with an index taken from a value
with X and Z.

- 7.4.6 L8235-8237: "If an index expression is out of the address bounds or
  if any bit in the address is X or Z, then the index shall be invalid. The
  result of reading from an array with an invalid index shall return the
  default uninitialized value for the array element type."

## `class_regions.sv`: Postponed evaluations and asynchronous aborts

A function with narrow locals is called by `$strobe` at each rising edge and
by `$monitor`, whose argument changes at each falling edge: both evaluate it
in the Postponed region. A process stores narrow locals every nanosecond
while an assertion with `disable iff` is active; a pulse of the reset aborts
the attempt that started at `a == 2`, and the attempt of `a == 5` fails.

- 21.2.2 L36480-36481: `$strobe` displays "at the end of the current
  simulation time, when all the simulation events have occurred".
- 16.13 L24455-24457 and L24471-24472: "If prior to the completion of that
  evaluation the disable condition becomes true, then the overall evaluation
  of the property results in disabled"; the values in the disable condition
  "are those in the current simulation cycle, i.e., not sampled."

## `nested_invalid_defaults.sv`: invalid nested reads keep the element type

A defect found by the shape checks: a read through an invalid outer index of
a queue or associative array of queues (`qq[7][0]`, `aq[2][0]` with no entry
2) returned a 1-bit unsigned 0 instead of the element type's default, and
storing it changed the target variable's width and sign (`int n` then
printed `0` without its padding and `n - 1` as 4294967295; a `logic [7:0]`
target got 0 instead of all X). Dynamic arrays already returned the default.
Unlike the files above, this `.out` is not the output before the change.
The trusted simulator stops on such an out-of-bounds reference (decision
S06-D1 follows the clause text instead), so the expected lines are its
output for the same source with each nested read replaced by a read of the
same element type through an invalid index of a one-level queue (`t[7]`,
`lt[7]`).

- 7.4.6 L8235-8237 (quoted above): an invalid index reads "the default
  uninitialized value for the array element type".

