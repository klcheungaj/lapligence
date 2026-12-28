# Frame-resident value cells

`sim_frame_cells` runs these tracked inputs through the CLI in both optimizer
modes. `reuse.sv` checks packed, real and string locals across suspension, early
return, named-block disable and repeated calls to one frame. `finish.sv` checks
zero-resume packed/real cells before `$finish`. Packed cells of
at most 64 bits and real cells own nothing and register no scope node; wide
cells keep theirs (`feature_completion/ki_simb_scopes`). A coroutine's cell
that owns nothing is a pooled C local while no resume point lies in its block,
else a pooled frame field.
`ref_wait_fork.sv`
checks a local passed by ref to a timing task, joined captures and a detached
capture after task return. `local_event.sv` checks `@(local)` descriptor identity
and cancellation in an initial process; local event controls inside a task are
not currently admitted by lowering. Generated-source
assertions verify unregistered narrow cells, intrusive registration of string
cells and the conservative heap fallback.

IEEE 1800-2009 forbids NBA writes and monitor/strobe deferred tracing of
automatic variables. `nba_return_rejected.sv` and `deferred_rejected.sv` preserve
those frontend rejections. Native `frame_cells_probe.c` independently exercises
a queued NBA whose heap descriptor survives lexical exit alongside intrusive
cells. Clocking automatic sources are also outside the admitted lowering
contract. Typed eligibility tests cover those rejected or native-only retention
edges without claiming unsupported HDL acceptance. Existing DPI/VPI, mailbox,
clocking, assertion, kill and unwind suites remain regression coverage.

`static_effect_site.sv` checks that a function a static initializer reaches, whose
nonblocking assignment carries the run-time static-initializer check (S13-D5),
keeps its locals in stack cells: the check reads only the current initializer.
13.4.4 L18993: "Calling a function that tries to schedule an event that cannot become
active until after that function returns shall be allowed provided that the thread calling
the function is created by an initial procedure, always procedure, or fork block".

`local_stores.sv` checks blocking stores to locals in frame cells, which the
runtime stores without publication (`llg_ba_local`): whole, selected,
truncating and sign-extending writes, a loop that overwrites a local under an
X condition, and a local kept across delays; a local that a fork branch waits
on keeps the publishing write and wakes its waiter.
`SystemVerilog-1800-2009.txt` 10.4.1 L13003: "A blocking procedural assignment
statement shall be executed before the execution of the statements that
follow it in a sequential block (see 9.3.1)."; 12.4 L17130: "If it evaluates
to false (that is, has a zero value or the value is x or z), the first
statement shall not execute."

`array_reads.sv` checks locals of functions that read unpacked array
elements: a loop index and an accumulator over two tables (called from a
clocked procedure), locals that index an array and select a bit of the
element, an index with an unknown bit and a bit select out of range. An
element read copies the cell out of the array's storage and reads locals only
as its indices and selects, so every local is a frame cell (`llg_ba_local`)
rather than a heap value scope. The expected output is that of a trusted
commercial simulator.
`SystemVerilog-1800-2009.txt` 7.4.6 L8235-8236: "If an index expression is
out of the address bounds or if any bit in the address is X or Z, then the
index shall be invalid. The result of reading from an array with an invalid
index shall return the default uninitialized value for the array element
type."; 11.5.1 L15738-15740: "If the bit-select is out of the address bounds
or the bit-select is x or z, then the value returned by the reference shall be
x."

`random_draws.sv` checks that an automatic function drawing from the process
stream keeps its locals in frame cells, written by the local stores
(`llg_ba_local` and its forms): `$urandom` and `$urandom_range` take values,
and no address of a local crosses the call. The draws are masked or of one value, so
the output equals the trusted commercial simulator's. 18.13.1 L31018-31021:
"function int unsigned $urandom [ (int seed ) ] ; The seed is an optional
argument that determines the sequence of random numbers generated. The seed
can be any integral expression."

`active_locals.sv` checks the locals of bodies that run only in the Active
region, which take their blocking stores in line (`Frame::active_locals`):
a clock domain member's loop counter, a combinational member's accumulator,
a function only the combinational member calls and a function nothing calls.
Functions that the initial process, a `$strobe` argument or a task also
calls keep `llg_ba_local`. In
`active_locals_abort.sv` an asynchronous `accept_on` makes every changing
local store re-evaluate its condition, so a function only a clock domain
member calls keeps `llg_ba_local` too. The expected outputs are those of a
trusted commercial simulator (the second with its SystemVerilog 2009
assertion extensions enabled).
`SystemVerilog-1800-2009.txt` 4.4.2.2 L3147-3148: "The Active region holds the
current active region set events being evaluated and can be processed in any
order."; 16.13.14 L25249-25250: "The properties accept_on and reject_on are
called asynchronous abort properties"; 12.7.1 L18082-18083: "This creates an
implicit begin-end block around the loop, containing declarations of the loop
variables with automatic lifetime."

`static_block_vars.sv` checks that the variables of a member's block, static
by default, keep their values between turns as module storage, which the
in-line local stores leave alone (the expected output is that of a trusted
commercial simulator). `SystemVerilog-1800-2009.txt` 6.21 L6896:
"Variables declared inside a static task, function, or block are local in
scope and default to a static lifetime."

`block_entry.sv`, `block_disable.sv` and `fork_capture.sv` check block
automatics in processes, tasks and functions whose other statements are not
all proven (queue methods): an unproven form excludes only the locals of the
lexical scopes that hold it, so the loop and block locals elsewhere in the
body are frame cells (pooled when they own nothing, else with a scope node
outside the address index). `block_entry.sv` checks that they take their
declared initial value at every entry, in loops with and without delays, in a
task two processes run at once and in a recursive function whose block
locals live across the recursive call; `block_disable.sv` leaves blocks with
wide automatics live by a `disable` from inside and from another process,
by `disable fork` and by `$finish`; in `fork_capture.sv` a `join_none` branch
reads its block's automatics, which keep their shared activation frames. The
expected outputs are those of a trusted commercial simulator.
`SystemVerilog-1800-2009.txt` 6.21 L6896-6898: "Specific variables within a
static task, function, or block can be explicitly declared as automatic. Such
variables have the lifetime of the call or block and are initialized on each
entry to the call or block"; L6908-6909: "The lifetime of a fork-join block
(see 9.3.2) shall encompass the execution of all processes spawned by the
block. The lifetime of a scope enclosing any fork-join block includes the
lifetime of the fork-join block."; L6913-6914: "Hierarchical references shall
not be used to access these variables by name."; 9.3.2 L11430-11432:
"join_none The parent process continues to execute concurrently with all the
processes spawned by the fork. The spawned processes do not start executing
until the parent thread executes a blocking statement."; 9.6.2 L12387-12388:
"The disable statement shall terminate the activity of a task or a named
block. Execution shall resume at the statement following the block or
following the task-enabling statement."; 9.6.3 L12548: "The disable fork
statement terminates all active descendants (subprocesses) of the calling
process."
