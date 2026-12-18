# fixed_array_pages fixtures

Large unpacked arrays kept in descriptor storage
(`src/sim/rt/scheduler/fixed_arrays.c`): cells live in lazily allocated
pages, found through one page table up to 32,768 cells and through a top
table of directories above (`tests/sim_fixed_array_pages.rs`). Each fixture
runs in both optimizer modes; the `.out` files hold the industry-standard
behaviour, and the values below were also computed independently of llg.
The paging bound itself (`LLG_FIXED_PAGED_CELLS`, 2^27 cells) is covered on
both sides by the runtime probe
`tests/runtime_value_storage/fixed_array_storage_probe.c`, and arrays above it
by `feature_completion/ki_simb_arrays_big`.

Clauses (`SystemVerilog-1800-2009.txt`):

- 6.8 Table 6-7 (L5309-5315): "4-state integral 'X", "2-state integral '0":
  unwritten cells.
- 21.4 (L37237-37238): "$readmemb and $readmemh—read and load data from a
  specified text file into a specified memory array"; L37257-37258: "The
  start_addr and finish_addr arguments apply to the addresses of the unpacked
  array selected by memory_name."
- 21.5 (L37462-37463): "The $writememb and $writememh system tasks can be used
  to dump memory array (see 7.4.4) contents to files that are readable by
  $readmemb and $readmemh, respectively."
- 7.4.3 (L8091-8095): "Reading and writing the array, e.g., A = B" and
  "Equality operations on the array or slice of the array, e.g., A==B".
- 7.6 (L8436-8437): "Assignment shall be done by assigning each element of the
  source array to the corresponding element of the target array."
- 9.4.2 (L11807-11809): "An implicit event shall be detected on any change in
  the value of the expression. [...] A change of value in any operand of the
  expression without a change in the result of the expression shall not be
  detected as an event."
- 16.9.3 (L22640-22641): sampled value functions "may be used as expressions
  in procedural code as well"; L22767-22768: "$past returns the value of
  expression1 that was sampled in the Preponed region of a particular time
  step strictly prior to the one in which $past is evaluated", and L22770-22772
  without such a step "the result of evaluating expression1 using the initial
  values".

`readmem_million.sv`: `src[i] = i * 'h9e3779b1 ^ (i >> 5)` (32 bits) for
i < 1,000,000, written with `$writememh` and loaded with `$readmemh` into
cells 0 to 999,999 of a 1,048,576-cell memory. The sum of all words is
`bf0940e0` and the XOR of `mem[i] + i` is `41787200` (both modulo 2^32); the
sum of `mem[999999 - 977 j]` for j = 0 to 1023 is `a122c300`; cells 0, 32767,
32768 (the first cell of the second directory) and 999,999 hold `00000000`,
`1ea105b0`, `bcd88400` and `5e65ee9e`; cells 1,000,000 and 1,048,575 were
not loaded and are X.

`sparse_huge.sv`: two arrays of 2^24 cells (the former generated-model ceiling)
with ten cells written each: `big[1677721 i + 3] = i + 1` and
`bytes[1677721 i + 5] = i + 10` for i < 9, and the last cells. Of the 100,000
cells `167 i + 1` none was written, so all read X and 0. `@(big[k])` with
`k = 9000000` wakes at 1 and 3 (writes to `big[k]`), not at 2 (a write to
`big[k + 1]` leaves `big[k]` unchanged); `@(big[16777214])` wakes at 4 only.

`directory_bound.sv`: `at_bound` has 32,768 cells (one page table) and the
others 32,769 or more (two levels). Unwritten cells read X (`at_bound[100]`)
or 0 (`above[16384]`); a whole copy compares equal until `copy[32768]`
changes; a nonblocking whole copy shows at its NBA region (0 before, `0009`
after). `$past(hist[idx])` with `idx = 35000`, the cell incremented at each
falling edge: at the first rising edge there is no earlier one, so the
initial value 0; then 0, 1 and 2 against current values 1, 2 and 3.
