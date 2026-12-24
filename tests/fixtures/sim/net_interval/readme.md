# net_interval fixtures

Undriven net-array cells and large, sparsely driven net arrays
(`tests/sim_net_interval.rs`). Expected values are hand-computed from the
net type rules: an undriven `wire` cell reads `z`, `tri0`/`tri1` read their
pull value, `supply1` reads `1`, and a whole-array inout peer takes the
collapsed type of IEEE 1800-2009 Table 23-1.

- `undriven_cells.sv`: undriven cells of several net types, a collapsed
  `tri1` inout formal, `%v` strengths, dynamic reads and force/release of an
  otherwise undriven cell.
- `inout_65537.sv`: whole net-array inout port, 65,537 cells, two drivers.
- `udp_200000.sv`: one UDP output bit in a 200,000-cell `wire [7:0]` array.
- `cell_drivers_4500.sv`: one loop-generate continuous assignment per cell of
  a 4,500-cell array reading a sparse source, plus a second driver on cell 10
  (`0x0011xx`: equal bits resolve, opposite ones read `x`). Clauses
  (`docs/specification/SystemVerilog-1800-2009.txt`):
  - 27.4, lines 46122-46123: "its value within each instance of the generate block
    is the value of the index variable at the time the instance was
    elaborated" (`n[g] = src[g] ^ 8'(g)`, so `n[i]` is `(7i mod 256) ^
    (i mod 256)`, summing to 498568).
  - 6.6.1, line 4771: "Logical conflicts from multiple sources of the same
    strength on a wire or a tri net result in x (unknown) values." (cell 10:
    `8'h4c` against `8'h0f`; a `z` driver adds nothing while `en` is 0).
- `whole_drivers.sv`: `assign n = src` over 6,000 cells from a sparse source
  and over 1,000 signed cells from a dense one, a member reading one cell of
  each, an event control on one cell and a force/release of another. Sums
  are hand-computed: `n[i] = (3i) mod 256` (762712), `d[i]` is `5i - 2000`
  wrapped to 12-bit signed (-280740), `m = n[5] + d[7]` in a 12-bit unsigned
  context truncated to 9 bits (98, then 14 once `d[7]` is -1). Clauses:
  - 10.3.2, lines 12819-12820 (`SystemVerilog-1800-2009.txt`): "Assignments
    on nets or variables shall be continuous and automatic. In other words,
    whenever an operand in the right-hand expression changes value, the
    whole right-hand side shall be evaluated."
  - 7.6, lines 8436-8437: "Assignment shall be done by assigning each
    element of the source array to the corresponding element of the target
    array. Correspondence between elements is determined by the left-to-right
    order of elements in each array."
  - 10.6.2, lines 13397-13398: "When released, the net shall immediately be
    assigned the value determined by the drivers of the net." (`n[3]` reads
    `09` again).
- `procedural_cell.sv`: nearest illegal form, a procedural write to a net cell.
