# RTL-105 frontend admission: uwire inout ports; runtime-selected variable continuous assignments reject

IEEE 1800-2009 §§6.5, 6.6.2, 7.4.6, 10.3, 10.3.2, 11.5.1, 11.5.3,
23.3.3.6–23.3.3.7 and Annex A.3.3/A.6.1/A.8.5 supply the oracles. Every `.out`
file is hand-derived from those clauses. Positive sources run through the
public CLI in both optimizer modes, on the legacy, compact/portable and compact/GMP value backends, and after snapshot/Db
destruction.

- `uwire_inout_formal`: ANSI and non-ANSI `inout uwire` formals. §6.6.2 forbids
  only multiple drivers and pass-switch terminals, and §§23.3.3.6–23.3.3.7
  collapse the formal with the actual, so the collapsed net keeps one driver:
  inside the child, in the parent with a reader-only formal, uwire on both
  sides, and a two-level chain with one bit driven at each level.
- `uwire_concat_inout`: uwire nets concatenated on an inout port (RTL-099 probe
  p06) are collapsed bit by bit, not driven by the connection. The child may
  drive one bit and the parent another; a plain wire beside a uwire in the same
  concatenation keeps its own multiple drivers; a selected uwire bit, a uwire
  and a wire concatenate onto an `inout uwire` formal.
- Negatives: two drivers of a collapsed uwire formal (child and parent) or of a
  concatenated uwire bit, two drivers inside the module of an `inout uwire`
  formal, a uwire formal on a pass switch, a runtime select on a net and on a
  gate output terminal (both `net_lvalue`, constant select), and runtime
  selects on variables beside a procedural writer, below a constant row and
  beside a second continuous writer (decision SB-D2).

## Legality of `assign a[i] = x` on a variable

Illegal (decision SB-D2, changed: RTL-105 admitted it from the grammar).
`continuous_assign` has a second form, `assign [delay_control]
list_of_variable_assignments` (§10.3, A.6.1), whose `variable_lvalue` A.8.5
builds from non-constant selects, but Table 10-1 (§10.2,
`SystemVerilog-1800-2009.txt` L12727-12730) lists as continuous assignment
left-hand sides only "Net or variable (vector or scalar)", "Constant
bit-select of a vector net or packed variable", "Constant part-select of a
vector net or packed variable" and "Concatenation or nested concatenation of
any of the above left-hand sides". An industry-standard simulator rejects the
runtime forms too. The local frontend patch still binds them, so llg rejects
them after import, at the target
([ki_simb_defects](../ki_simb_defects/readme.md)). A variable output port
connected to a runtime select stays an implied continuous assignment
(§23.3.3.2, decision A19-D95).
