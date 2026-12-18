# simb-class-wide: wide values by their words, same observations

Fixtures of the simb-class-wide task: a wide value (65 to 4096 bits) is
computed on its words by the kernels of `rt/value/words.h` while no operand
holds X or Z, a selected store updates the bits of a wide variable in place,
and the runtime publishes wide writes from pooled snapshot words
([suite](../../../../sim_feature_completion/ki_simb_class_wide.rs)). Each
source runs through the public CLI in both optimizer modes on every value
lane, with `LLG_CO_DEBUG`. Line numbers refer to
`docs/specification/SystemVerilog-1800-2009.txt`.

Each `.out` is llg's output, identical before and after the change (for
`wide_concat_parts.sv`: before the change and after its fix), and a trusted
commercial simulator prints the same lines.

## `wide_stores.sv`: operators at 65, 128, 129, 512 and 1024 bits

One module instantiated at each width stores whole values of bitwise,
arithmetic, shift, concatenation, conversion and conditional expressions,
compares and reduces wide operands, writes constant, run-time indexed and
partly out-of-range selects into module variables and function locals, and
shifts values through a nonblocking register chain. Operands are known,
then hold X and Z, then are known again, then all X, so unknown bits enter
every target and leave it again; a two-state target converts them.

- 11.4.10 L15088-15091: "The logical right shift shall fill the vacated bit
  positions with zeros. The arithmetic right shift shall fill the vacated bit
  positions with zeros if the result type is unsigned. It shall fill the
  vacated bit positions with the value of the most significant (i.e., sign)
  bit of the left operand if the result type is signed."
- 11.4.12 L15220-15221: "A concatenation is the result of the joining
  together of bits resulting from one or more expressions."
- 11.5.1 L15784-15788: "Part-selects that are partially out of range shall,
  when read, return x for the bits that are out of range and shall, when
  written, only affect the bits that are in range."
- 6.11.1 L5486-5490: "When a 4-state value is automatically converted to a
  2-state value, any unknown or high-impedance bits shall be converted to
  zeros."

## `wide_observers.sv`: force, `$monitor` and nets of one wide bus

A 200-bit variable is forced while whole and selected stores run, then
released and stored by selects; a monitored 200-bit variable takes selected
stores with X and Z entering and leaving; two module ports and a
concatenation read slices of a 320-bit bus whose slices change one at a
time, and a third port reads two 100-bit nets as one concatenation while
each takes X or Z and loses it again.

- 10.6.2 L13388-13392: "A force statement to a variable shall override a
  procedural assignment, continuous assignment or an assign procedural
  continuous assignment to the variable until a release procedural statement
  is executed on the variable. When released, then if the variable is not
  driven by a continuous assignment and does not currently have an active
  assign procedural continuous assignment, the variable shall not
  immediately change value and shall maintain its current value until the
  next procedural assignment to the variable is executed."
- 21.2.3 L36516-36518: "each time a variable or an expression in the
  argument list changes value [...] the entire argument list is displayed at
  the end of the time step".

## `wide_concat_parts.sv`: narrow operands extended to wide parts

Concatenations and a packed-structure pattern whose parts are 8-bit operands
cast to 65 and 100 bits, signed and unsigned, while the operands are known,
hold X or Z, and are known again. Such a part is extended to its own width
before it is placed: an early version placed the narrow word with the part's
wide width and printed zeros.

- 6.24.1 L7275-7277: "If the expression is assignment compatible with the
  casting type, then the cast shall return the value that a variable of the
  casting type would hold after being assigned the expression."
- 10.7 L13453-13455: "When the right-hand side evaluates to fewer bits than
  the left-hand side, the right-hand side value is padded to the size of the
  left-hand side. If the right-hand side is unsigned, it is padded according
  to the rules specified in 11.6.1. If the right-hand side is signed, it is
  sign-extended."
