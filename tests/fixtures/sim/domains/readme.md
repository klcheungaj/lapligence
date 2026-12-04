# Clock domains

`sim_domains` runs these tracked inputs through the CLI in both optimizer
modes and checks the member table of the generated model
(`llg_domain_member_table`, one bit per startup process), which a model with
the VPI catalog does not have. Decision T1-D16: the plain clocked processes
whose event controls arm one list of signals and edges wait as one process
and run back to back, in declaration order, when the list fires; the
processes of a module come before those of its instances.
`SystemVerilog-1800-2009.txt` 4.7 L3465-3466: "One source of nondeterminism is
the fact that active events can be taken off the Active or Reactive event
region and processed in any order."; 4.6 L3443: "Nonblocking assignment
updates shall be performed in the order the statements were executed".
Every expected output is the output of a trusted commercial simulator. The
clocks are `bit` variables or have no initializer: that simulator sees an
event in the initialization of a `logic` variable at time 0, llg does not
(T0-D1).

`edges.sv`: three processes of the testbench and three in each of three
instances of one module (shared bodies) on both edges of one clock: one
domain per edge, 12 members. At every edge the testbench's processes print
first, in their order, then the instances in theirs. A member's blocking
store into its own variable (`seen`) is read only by itself.

`lists.sv`: `always_ff @(posedge clk or negedge rst_n)` registers with a
reset, a register on `posedge clk`, the same list in the other order and a
change list of the clock: four domains, 7 members. A reset and a clock edge in
one time step wake each domain once; the values printed are those before the
nonblocking updates. 9.4.2 L11805: "An edge shall be detected whenever
negedge or posedge is detected."

`updates.sv`: three processes of the testbench and two instances update one
variable (`w`, twice in one process), one array element (`mem[i]`, from the
testbench and through hierarchical names) and the next element. The last
declared writer's update is the last one performed: `w` is 3 and `mem[i]` is
2 (the second instance) at every edge, `shared` holds the second instance's
value. 10.4.2 L13045-13046: "The nonblocking procedural assignment statement
can be used whenever several variable assignments within the same time step
can be made without regard to order or dependence upon each other."

`excluded.sv`: processes on the clock that are no members, next to members
of its domain: an `iff` qualifier, a delay in the body, a blocking store a
process on the other edge reads, a call of an automatic function that stores
into a module variable, a named event trigger and a clock divider that stores
its clock with a blocking store. The processes on the divided clock form a
domain of their own. The processes that are no members only store, and the
reader on the other edge prints what they stored, so the output does not
depend on their order: 6 members.

`xz_clock.sv`: a four-state clock through 0, x, 1, z (IEEE 1800-2009
Table 9-2), the least significant bit of a vector clock, a pulse that returns
to its old value before the check, and a clock that a nonblocking assignment
drives. 9.4.2 L11772-11773: "A negedge shall be detected on the transition
from 1 to x, z, or 0, and from x or z to 0" and "A posedge shall be detected
on the transition from 0 to x, z, or 1, and from x or z to 1"; L11807-11808:
"An edge event shall be detected only on the least significant bit of the
expression." The members count their wakes with nonblocking assignments that
`$monitor` prints: the pulse at 10 ns wakes nobody (T1-D11), the vector's
posedge counter moves at 13 and 16 ns only. 8 members.
