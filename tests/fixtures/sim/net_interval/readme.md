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
- `procedural_cell.sv`: nearest illegal form, a procedural write to a net cell.
