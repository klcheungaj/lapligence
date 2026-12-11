# simb-netarrays: cells of net arrays that hold their driver's value

Fixtures of the simb-netarrays task: a net-array cell whose whole width is one
plain group (one strong, undelayed driver per bit, SB-D6) keeps that value in
the array cell itself, so a chain of instances connected through an array of
nets costs what the same chain through scalar nets costs
([suite](../../../../sim_feature_completion/ki_simb_netarrays.rs)). Line
numbers refer to `docs/specification/SystemVerilog-1800-2009.txt`.

Every `.out` is the output of a trusted commercial simulator on the same
source, and llg prints the same lines before and after the change.

- 7.4.2 L8057-8058: "Elements of net arrays can be used in the same fashion
  as a scalar or vector net. Net arrays are useful for connecting to ports of
  module instances inside loop generate constructs (see 27.4)."
- 6.6.1 L4768: "A wire net can be used for nets that are driven by a single
  gate or continuous assignment."
- 23.3.3.3 L41500-41501: "An output can be connected to a net or variable (or
  a concatenation of nets or variables) of a compatible data type."
- 10.3.2 L12819-12821: "whenever an operand in the right-hand expression
  changes value, the whole right-hand side shall be evaluated. If the new
  value is different from the previous value, then the new value shall be
  assigned to the left-hand side."

## `cell_chain.sv`: a chain of instances through one array of nets

Eight instances of `stage` connected through `wire [15:0] x[9]`: a continuous
assignment drives `x[0]`, each instance's variable output port drives the
next cell and reads the previous one through a net input port. The cells are
also read at a run-time index (`x[cnt % 9]`), by an event control on one cell
(`@(x[3])`) and through hierarchical names of the formals (`g[3].u.b`,
`g[5].u.a`). Every cell is stored; the suite runs it also with `--vpi`, where
every cell keeps its net.

## `cell_kinds.sv`: stored cells next to cells that keep their nets

One `wire [7:0] y[8]` whose cells have different drivers and readers. Stored:
`y[0]` (a narrower continuous assignment), `y[2]` (a net output port) and
`y[3]` (a variable output port). Kept: `y[1]` (two part drivers, one group
each), `y[4]` (read by a signed input port), `y[5]` (forced and released,
10.6.2 L13371-13372: "a force can be applied to nets as well as to
variables"), `y[6]` (its strength is printed with `%v`) and `y[7]` (no
driver: it stays `z`).
