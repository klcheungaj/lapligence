# Frame-resident value cells

`sim_frame_cells` runs these tracked inputs through the CLI in both optimizer
modes. `reuse.sv` checks packed, real and string locals across suspension, early
return, named-block disable and repeated calls to one frame. `finish.sv` checks
zero-resume packed/real cells kept in the frame after `$finish`. Packed cells of
at most 64 bits and real cells own nothing and register no scope node; wide
cells keep theirs (`feature_completion/ki_simb_scopes`).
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
