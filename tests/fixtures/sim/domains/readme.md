# Clock domains

`sim_domains` runs these tracked inputs through the CLI in both optimizer
modes and counts the members of the generated model by their event controls
(`llg_domain_join_*`), which a model with the VPI catalog does not have. Decision T1-D16: the plain clocked processes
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

`turns.sv`: the turns of members (a member arms its event control once, to
join; each turn resumes it there and ends at the end of its statement).
Two domains wake on the clock's posedge (`@(posedge clk)` and the stages'
`@(posedge clk or posedge rst)`) next to a negedge domain and two change
domains (`@(h)`, `@(w)`). Another process disables the named blocks of two
members (`s1.body`, `s2.body`) while they wait; 9.6.2 L12440-12441: "If the
block is not currently executing, the disable has no effect." A member
updates `h`, the 72-bit `w` and a cell of `mem` first with an update that
leaves it as it is and then, when `en` is set, in the same turn with one
that changes it, between updates of `a` and `b`; the observers of `h` and
`w` print once per change; 4.3 L3039-3040: "Every change in state of a net
or variable in the system description being simulated is considered an
update event." Two clocked processes that call
`$urandom` are no members; they seed with 17 at their first turn and draw
equal streams (`same=1`); 18.13.1 L31020-31022: "The seed is an optional
argument that determines the sequence of random numbers generated. [...]
The random number generator (RNG) shall generate the same sequence of
random numbers every time the same seed is used." The loop whose control
sits inside a named block (`wrap`) is no member either; disabled while it
waits there, it starts its block again. 8 members.

`step_limit.sv`: a member whose loop charges four steps per turn and whose
turn charges one more (the budget point at the end of its statement), with
two posedges of the clock in one time step at 15 ns. As written its output
is `step_limit.out`, the reference's. With `LLG_PROCESS_STEP_LIMIT=8` (llg's
step budget, a policy the standard does not have) the ninth step, the last
loop step of the second turn at 15 ns, stops the run with the
nonconvergence error naming the process, after the first two lines. 1
member.

`skip.sv`: idle member turns (`simulator.skip_idle`, on by default with
optimization) over 100 cycles. Fifteen members of the testbench and one in
each of four instances of a module (one shared body) read storage that one
kind of writer changes now and then: a continuous assignment, a net of two
drivers, a gate, the low bits of a vector whose high bits change every
cycle, a real variable, a register of another member, a private and a
static block variable read back, a function call, a module port, and array
cells at a run-time index: of a memory only the testbench writes, of one a
member writes and a continuous assignment reads as well (so it keeps its
contents marker anyway), of a four-cell one a member writes (watched cell by
cell), through a function, and of an array a whole-array assignment
rewrites; one counts every cycle. They watch what they read and assign
(not `idx`, which nothing writes) and skip the turns where none of it
changed (`sim_domains` counts the turns skipped, and in a `LLG_CO_DEBUG`
model each skipped turn runs and must change nothing). Ten members may not
skip and run every turn: a `$time` condition, `$past`, a print, a variable a
`force` changes, an array a task's output argument fills, the reader of a
65-cell array a member writes that nothing else watches (a marker would cost
every write, and it has more cells than a member watches one by one), the
three writers of memories whose cells the testbench also stores, and `w`,
which the testbench also updates before the edge in one time step. 16.9.3
L22804-22806: "$past is evaluated in the current occurrence of (posedge clk)
and returns the value of b sampled at the previous occurrence of (posedge
clk)."; 10.6.2 L13390-13392: "When released, then if the variable is not
driven by a continuous assignment [...] the variable shall not immediately
change value and shall maintain its current value until the next procedural
assignment to the variable is executed."; 4.6 L3443 (above) for `w`: the
member's update is executed after the testbench's and is the one that
stays. 29 members, 19 of which may skip; the model names their read sets at
16 joins. Every expected value is the reference's, and the same with
`--no-skip-idle`; so are the waveforms.

`empty_reads.sv`: two members whose turns read no storage, a constant update
and a call whose argument is its default, so the read sets they name are
empty and the only ones of the model (the readers are built from no entry).
13.5.3 L19213-19214: "The default_expression is evaluated in the scope
containing the subroutine declaration each time a call using the default is
made." `sim_domains` also builds it with GCC or Clang trap-mode
`nonnull-attribute` checks. 2 members. The expected values follow from the
source alone: the trusted simulator was not reachable when the fixture was
added.

`cells.sv`: two instances of a chain whose cells `st[0]` to `st[4]` each one
member updates at a constant index (`st[0]` and the four stages of a
generate loop), with a member that reads the last cell, and three members of
the testbench that update and read single cells of `big`, an array of 100
cells, more than a member watches one by one. Every member may skip its idle
turns (15 members, one cell or signal in each read set: a cell's writer
needs no other writer of the array to stay away from that cell). The input
changes every 20 cycles. 4.6 L3443: "Nonblocking assignment updates shall be
performed in the order the statements were executed". `sim_domains` also
runs it with the skip report and the `LLG_CO_DEBUG` oracle, which runs every
turn it would skip and checks that it changes nothing.

`views.sv`: nine instances of one module whose member copies its input
port, bound to a constant select, a net-array element or a concatenation of
nets, so the formal is a net alias view of the nets' bits (or, for the
net-array element, the cell itself). One kind of writer changes each view's
nets every 100 ns: a continuous assignment, another instance's output port,
gates, a net of two drivers (one enabled at a time), a net delay, a `force`
and `release` of the nets and a `force` and `release` of the view itself
(`t_viewed.d`). The members reading views watch their visible cells and skip
their idle turns (8 members, one read set each); the one bound to the
net-array element reads a cell no read set names and runs every turn.
10.6.2 L13397-13399: "A force procedural statement on a
net shall override all drivers of the net—gate outputs, module outputs, and
continuous assignments—until a release procedural statement is executed on
the net. When released, the net shall immediately be assigned the value
determined by the drivers of the net."; 10.3.2 L12911-12912: "This syntax,
called a net delay, means that any value change that is to be applied to
wireA by some other statement shall be delayed for ten time units before it
takes effect."; 4.3 L3039-3040 (above). `sim_domains` also runs it with the
skip report and the `LLG_CO_DEBUG` oracle, which runs every turn it would
skip and checks that it changes nothing. Every expected value is the
reference's, and the same with `--no-skip-idle`.

`port_copies.sv`: `logic` input ports of registers that keep variables of
their own and follow one source through their port connections: the `bit`
clock (a conversion), a reset that starts at 0 (decision A21-D2 keeps its
ports, as their change from x to 0 at time 0 is a negedge the registers
see), the same clock in two levels of instances (`mid` to `leaf`, back to
`bit`), and the inverted clock. Four registers of a ring sit in the two
branches of a generate loop, two more on a reset that starts at x (whose
ports share it), one on `~clk`. The members behind the ports of one source
wait on its first port: 4 domains (`sim_domains` counts their lists; one
per register before). The testbench prints what the registers stored and
counted: the ring's registers reset at 0 ns and again at 11 ns, the other
two at 2 ns; every register counts each clock edge once, the one on `~clk`
also its posedge from x at 0 ns. 4.9.6 L3574-3580: "Ports connect processes
through implicit continuous assignment statements or implicit bidirectional
connections. [...] If an input port, then a continuous assignment from an
outside expression to a local (input) net or variable"; 4.9.1 L3509-3511:
"A continuous assignment process is also evaluated at time 0 in order to
propagate constant values. This includes implicit continuous assignments
inferred from port connections (see 4.9.6)."; 9.4.2 L11772-11773 (above).
The lines are those of a trusted simulator.
