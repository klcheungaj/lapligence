# Runtime scheduler

## Frame-resident cells

Process ABI 3 exposes the scope-node layout and adds caller-owned packed/native
registration. Scope
links are runtime-owned even when node/cell memory belongs to a frame or outer
C scope. Do not copy a live node or register it twice. Register only empty
packed/zero-initialized native cells, and reinitialize after end before reuse.
Normal end, disable, kill and cleanup use the existing lexical scope chain and
destructor order; drain it before destroying root/embedded/arena frames. Retained
heap cells still detach until final release. Intrusive scope end requires exactly
one lexical reference; an outstanding retain fails before unlinking the owner.
Both paths keep the exact-pointer index and call `llg_clocking_forget_signal`
on every packed descriptor at final release, except packed frame cells
registered by `llg_value_scope_register_cells`: the emitter's proof keeps
their addresses from every retainer below and from every publishing write,
so, like the temporaries, they skip both.
Coroutine nodes/cells must reside in the frame even without resume sites:
termination can return from the C entry before the runtime drains its owners.
Only frame-less functions with common-return cleanup may use C-stack cells.
A cell that owns nothing (a compact packed cell of at most 64 bits or a real,
outside a VPI catalog model) registers no node at all: the emitter's proof
excludes every retainer below, so neither the index nor a release would ever
see it ([storage](../../emit_c/storage.md#storage-references-and-publication)).
A frame's evaluator temporaries (`llg_value_scope_begin_temporaries`) are a
heap scope outside the index that is not forgotten at release either: no
retainer below ever receives a temporary's address
([evaluation](../../emit_c/evaluation.md)). The released scope joins the
same cache as indexed scopes of its count.

The emitter's [typed proof](../../emit_c/storage.md#storage-references-and-publication)
excludes the following retainers or supplies the indicated cleanup:

| Descriptor retainer | Lifetime rule for intrusive locals |
| --- | --- |
| `nonblocking.c` NBA/selected/masked/future/event-controlled writes and `dependencies.c` pending clocking drives | NBA target locals remain heap-backed; clocking/event captures are unproven. |
| `activations.c`, `reference_writes.c`, queue refs, output/inout/ref and foreign call descriptors | All address actuals remain heap-backed; reference descriptors themselves retain their existing heap scopes. |
| `storage.c` capture slots and `forks.c` joined/detached descendants | Captured forks and spawning callee effects fail the proof. |
| Wait snapshots, R2 subscriptions, expression/iff contexts and `wait_order` delivery | Local wait dependencies and context-free evaluator reads remain heap-backed; captured evaluator/qualifier contexts are unproven. Existing wake/cancel paths remove subscriptions before scope unwind. |
| R1 `dependencies.c` clock history and change records | Every final scope release forgets the exact packed descriptor before reuse; a registered clock descriptor is recorded without a waiter. The container runtime forgets the packed and real leaves of a record or fixed-array items array before freeing it (`llg_value_handle_hooks_t` `forget`, `llg_value_leaf_forget`), since generated code writes them in place. |
| Clocking sources, sampled histories, concurrent assertions, sequence clocks/local scopes | Clocking/sampled/assertion forms fail the proof; external owners retain their documented lifetime obligations. |
| `nets.c` inertial handles/targets, `force.c` targets/evaluators | These registrations fail the proof; model-lifetime sources keep their existing path. |
| `mailboxes.c` delayed delivery, pinned targets and reentrant publication snapshots | Mailbox/native service operations fail the proof. |
| VPI catalog/callback/call handles, DPI/foreign pointers and dynamic dispatch | These operations fail the proof; no frame cell is exposed through them. |
| Monitor/strobe/output callbacks and deferred assertion reports/action frames | Deferred readers/capture graphs fail the proof; legal persistent sources remain model-owned. |
| Synchronous write `value_target_pin` | The pin ends before the write returns. Proven locals have no waiter/foreign callback observer that could retain the target beyond scope end. |
| Container/object/alias/net and waveform registrations | These forms fail the proof. Ordinary by-value packed/string reads clone payloads; waveform events and formatting buffers own independent snapshots. |

Unknown typed operations fail closed. Native callers must separately meet the
same retainer obligations; registration never turns a borrowed frame into a heap
owner. The retained-destination guard catches reference-counted escapes, while
borrowed waiter/source/callback addresses require the caller's lifetime proof.

## Coroutines and arming

`llg_co` is packaged in the runtime archive and self-contained source exports.
Generated processes execute through `llg_co` frames, descriptors, anchors and
arenas. Keep `llg_co` free of globals and TLS.
Frames are POD; callers own embedded callee frames and the prefixes of anchored
callees. Under `LLG_CO_DEBUG`, root storage and newly acquired embedded/arena
callee payloads use `LLG_CO_POISON_BYTE` (`0xA5`) before initialization/argument
transfer. The emitter poisons dead sibling-overlay structs after scope owners
are drained, including nonlocal named-block exits and loop breaks. Common-return
cleanup precedes completed-frame payload poisoning, covering early returns.
Flattened scopes sharing live parent storage are excluded. Retained fork/ref/NBA cells stay heap-backed;
poisoning their dead frame pointers never touches retained payloads. Never poison
registered owners before destruction or a suspended frame. The byte pattern
makes stale reads observable; it is not a general read trap. Poison macros emit
nothing in release; llg_co ABI 1 and process ABI 3 remain unchanged.
Cancellation and the no-C-local-across-resume rule: `llg_co.h` header. Place
root frames immediately after their `llg_proc_t` record at `LLG_CO_ROOT(ch)`,
without forced padding or alignment. Place
anchored frames at `LLG_CO_ANCHOR_FRAME(anchor)` and preserve the corresponding
alignment assertions.

Every `llg_arm_*` that takes a specification array (signal, dependency, event,
wait-source or expression-descriptor list, including nested dependency arrays)
copies it before returning and keeps no pointer into it: generated coroutines
pass those arrays as compound literals in the arm call
([emitter](../../emit_c/evaluation.md)). The declaration in `llg_rt.h` states the copy
contract; an arm that must retain an array or an output address (the
`wait_order` result) must say so there and the emitter must then keep it in a
frame field or registered cell.

`llg_rt.h` defines `LLG_CO_HOST_ALLOC` before including `llg_co.h`, which then
declares the host hooks this runtime defines (`llg_co_host_chunk_alloc/free`,
`llg_co_host_oom`, `llg_co_host_bad_state`) and maps `LLG_CO_OOM` and
`LLG_CO_BAD_STATE` to them; `llg_co.c` alone receives the matching compile
definition because it includes the library header directly, so the library's
own reports also print as SIM-031/SIM-030 in the message layout while `llg_co`
includes no reporter header. The runtime owns one
non-TLS chunk cache for the simulation thread, bounded by the named
`LLG_CO_CHUNK_CACHE_MAX_BYTES` tunable. Segregated free lists make geometric
arena reuse a constant-time head lookup while retaining exact-size matching.
The cache exposes cumulative allocation/reuse/free and byte counters and releases
all cached chunks at cleanup. MT-1 gives each worker its own cache; do not move
mutable cache state into `llg_co`.

## Regions and processes

Use typed queues for all IEEE regions and PLI control points: Preponed, Active,
Inactive, Pre-NBA/NBA/Post-NBA, Pre-Observed/Observed/Post-Observed,
Reactive/Re-Inactive/Pre-Re-NBA/Re-NBA/Post-Re-NBA, Pre-Postponed/Postponed.
Fixed-point iteration: `llg_rt.h` header. The reactive set drains completely
before design work re-enters, and an assertion clock edge produced by the reactive
set returns the slot through Observed (SV 4.5, 24.3.1). Region-callback cancellation: `llg_schedule_region_callback_id` docs. `#0` enters Inactive/Re-Inactive;
NBA/Re-NBA preserve issue order. Postponed reports run monitors first, in
registration order, then strobes, the last issued first (S25-D6); a slot with
neither pays nothing. Preponed/Observed/Postponed views are immutable;
illegal writes or read-only scheduling fail controllably.

The step loop visits a region only when it has work: a queued process (bit
`r` of `g.queued_regions`, set by `enqueue_region` and cleared through
`region_queue_note` wherever a queue empties), a region callback due now, the
pending combinational members (Active), or switch work held for the first
region that may update nets. Region callbacks, inertial updates and switch
work are rare, so one word (`g.rare_work`) says whether any may exist: it is
set where each is queued and recomputed when time advances, and a step
without them tests that word instead of each list. Delayed nonblocking
updates join the NBA queues once, when time advances to them
(`step_advanced`): one is always due later than its issue, so the NBA pending
tests read only the queues and the held shadows. A region without work only becomes current: the
net and switch flush that ends a drain has nothing to do outside one
(`nets.c`, deferred net updates). The pending tests over a run of regions
(`design_pending`, `reactive_pending`, `observed_pending`, `*_before`) test
one mask, and scan the region callbacks only when the earliest is due now.
The Observed, reactive, Pre-Postponed and Postponed sets first test whether
any of their regions or their own steps (checker variables, assertions,
deferred reports, zombie fork groups, monitors, strobes) have work; an idle
set only makes its last region current. Region order, PLI control points and
the zero-delay pass count are those of visiting every region. Under
`LLG_CO_DEBUG` each skipped region is checked against its queue, callbacks,
members and deferred work, and the summary against every queue. A `#0` wait
sits in the zero-delay queue of its resume region, so the timed wake of every
step searches that queue alone.

Active coroutines are FIFO, behind the pending combinational members
("Combinational members" below). A blocking fork starts the pending `join_none`
children of its parent before its own (decision S09-D10). Each initial/always process, and each
link or continuous driver that is no combinational member, owns a coroutine; ordinary forks use `llg_fork`, captured forks `llg_fork_with_frame`.
Every spawn/fork call supplies an immutable `llg_co_desc_t`. The runtime
co-allocates and initializes its root frame after the process record and owns one
arena until that record is reclaimed, including kill and teardown paths.
A completed top-level process (static, assertion action or detached spawn) is
retired at completion, or when its last join_none group detaches, and freed at
the next `reap_retired_procs` boundary. Nonblocking updates belong to no process:
those of a completed or killed one commit. The exceptions (timed event triggers,
updates queued between `llg_nba_bind_begin` and `_end`, and assignments waiting
for the controls decision S09-D11 names: decision S09-D8) are
bound (`bound_updates.c`): an `llg_bound_update_t`, whose first member is a fork
group of kind `LLG_JOIN_UPDATE`, hangs in the issuer's `held_groups` until the
update commits, and the process that waits for such a control, when one does,
hangs there in a group of kind `LLG_JOIN_BOUND`. A named event of an assignment's
control is taken by a region callback after the turn that triggers it, so a
clocking event, which happens in Observed, queues its update from Active. So kill, disable fork, disable and `$exit`
reach them like held descendants, `wait fork` does not see them, and a process
that issues none carries nothing. A bound NBA names its binding in its locator,
the one test the commit of an ordinary update has anyway.
A variable whose every write is an untimed nonblocking assignment of one
module `always` procedure keeps a static shadow instead of queued records
(`llg_nba_shadow_t`, decided by `codegen/lowering/statements/nba_shadows.rs`):
`llg_nba_shadow`/`llg_nba_shadow_selected` apply each update to the shadow's
value. An update that leaves the variable as it is while the shadow holds
nothing is no update event (IEEE 1800-2009 4.3) and touches nothing: a whole
update of at most 64 bits decides this in line (`llg_nba_shadow_v` and
`llg_nba_shadow_idle` in `llg_rt.h`, which take the variable's address from the
model, so the test reads the shadow's `next` and the variable's words, and no
number), a wider one and a selected one in the runtime. The first update of a
batch that changes the variable takes the sequence number its record would
have taken and links the shadow at the tail of `g.nba_shadow_head`, whose
numbers so rise with its order; later updates of the batch only replace the
value. A narrow update that does not finish in line
(`llg_nba_shadow_update_v`) stores its two words into the shadow's value,
which keeps the variable's shape from its first update on, so it reads no
shape; its sites run in Active-region turns, so only `LLG_CO_DEBUG` tests
the region. `commit_nbas` merges the shadows with the NBA queue by sequence and
writes each shadow's value once, where the batch's first record to change the
variable would have been written, so storages are first written, and their
changes settled, in the same order as queued records give. A shadow starts
a cache line and is whole lines (`llg_rt.h`), so an update and a commit each
read one line of it. A selected update
copies the variable into the shadow when it opens it: the single writer leaves
nothing else to change it before the commit. Shadows hold updates of the
issuing slot only, so they follow the matured batch, and a run that ends with
one held commits nothing
(`free_all_nbas` unlinks it; the model releases the value). The cells of a
small array whose every write is such an update of an element, and the
constant cells of an array that each have one such writer of their own, keep
a table of shadows the model leaves zeroed: `llg_nba_element_shadow_v` (once
its update may hold the entry), `llg_nba_element_shadow` and
`llg_nba_element_shadow_selected` set the entry's target to its cell and
continue as above, so a cell commits like a variable and an entry no changing
update reached costs only its untouched bytes (`llg_nba_shadows_destroy` skips
it).
A shadow whose target has no row commits as a plain store when the
plain-store rule below holds for it with no reader to mark
(`nba_shadow_plain`, `nba_shadow_store` in `nonblocking.c`): a value of the
target's width of at most 64 bits is compared and copied and the consumers of
every write run, with no change record, row lookup or publication. Its
plain-store fact shares the `row` word of the shadow (low bit set while the
target has no row), so the shadow stays 64 bytes, and outlives the rows of
other storage coming and going.
A shadow whose target's row has only the members' subscription commits as a
member's store (`comb_commit_store` in `combinational.c`), marking the readers
at the commit: a plain store of a value of any width when the rule holds,
the ordinary write otherwise, whose record the commit marks the readers for
as its check would, so that the check marks nobody (`comb_marked`). A late
cell, a forced target and the time-0 hold
keep the ordinary commit; the row flag `comb` marks a row with that
subscription. Members of one level run in the order of their marks, so
`commit_nbas` takes this path only until the batch opens a record whose check
marks members (`nba_change_marks_members`: a packed or real record of a `comb`
row that is no late cell and that no store marked for), and writes from then
on: all marks of a batch follow the order of its first writes either way. A
matured batch's check ends that state.
Fork children are freed with their zombie groups; finals never retire.
Creators release frame references after spawn; children release on completion,
cancellation and teardown. Joined children may borrow live parent cells; cancel
children before releasing parent storage. Completed parents remain alive for
detached descendants. A process that finishes while its fork groups still
hold live descendants keeps its handle linked (for `kill()` alone; other
methods see it terminated) and counts in its own group's `holding`; a group
that ends with a nonzero count moves to the parent's `held_groups` instead of
the zombie list. Kill and `disable fork` walk live and held groups, so they
reach descendants below finished processes (SV 9.6.3, 9.7); `disable` ends the
groups of either kind whose `owner_activation` chain names its target, also in
an activation that was left (decision S09-D9). When the last descendant ends,
the hold is released up the tree and the records are reclaimed. Process handles retain terminal identity separately from
coroutine storage: counted storage (process variables, by-value formals,
container elements) retains and releases; plain handle storage (class
properties, record leaves, non-input formals, results, fork-shared slots)
holds `llg_process_pin`ned handles, whose pin `llg_rt_cleanup` drops. Process
methods through a null handle and `await` on the caller are fatal.
A null handle of a built-in class is reported once, where it is used, at the
framed site generated code passes: generated code tests the receiver of a
process, mailbox or semaphore method before the call; a blocking operation and
an event wait test it and exit their arm, whose exit branch in the statement
reports it (`LLG_CO_AWAIT_OR`). Normal process completion returns `LLG_CO_DONE`; terminating
services set `chain.exiting` and the generated continuation returns
`LLG_CO_EXIT` after unwinding its lexical scopes.

Program processes launch Reactive with program-instance origin. Count initial
procedures separately from fork descendants: last-initial completion cancels that
origin's detached descendants; all-program completion ends simulation. `$exit`
cancels its thread's originating program and returns harmlessly without such origin.

Delayed Active-region calls (`llg_schedule_delayed_call`, used by VPI delayed
puts) each own one carrier: an unregistered process record (no registry
slot, handle, program or RNG stream) with a runtime coroutine
`#ticks; callback; done`. Its first turn runs at scheduling time and arms the
ordinary timer, so the call matures in timer order with process wakeups; a
zero delay enqueues it in Active instead. Kill, disable, program completion,
statistics (`processes=`) and the collector never see carriers; their timers
keep the run alive. A pending carrier sits on `g.delayed_calls` until its
callback starts; cancellation and cleanup discard it from there, and a
started one retires through `proc_retire_completed`.

Combinational members (decision T1-D15, `combinational.c`, whose header
comment is the design): a zero-delay continuous assignment, port link, gate or
`always_comb`/`always_latch`/`always @*` procedure that only computes stores
from what it is sensitive to is no process but a model function
(`llg_comb_fn_t`), with a rank, its level in the logic (`llg_comb_register`).
Registration asks each member to describe its dependency list and the packed
signals it stores, and builds one fanout per storage address: the members that
read it, with the bits they read, and one permanent subscription at the tail
of the storage's wait-source row whose waiter is the shared sentinel of kind
`W_COMB`. A publication by any other writer reaches the sentinel
(`publish_waiters_packed`/`_real` call `comb_published`) and marks the readers
whose bits changed; a member's own store (`llg_comb_store`) marks them at the
store and is a plain store, with no change record or publication, while the
row's only subscription is the sentinel and no per-write consumer (clocking
edge, bound marker, sampled-value history, clock-signal record, marked or
sampled array cell, value-scope cell) names the target. Every other
subscriber of a row stands in front of the sentinel's subscription, so it is
alone when its back-link is the row's head; the rule reads no row. Those
consumers bump `comb_observer_epoch` when they register (a value scope keys
only cells of frames and its own), which invalidates the plain-store fact
cached per fanout and per shadow (`plain_store_learn`). Any other store publishes
(`comb_store_published`) and sets `comb_marked` on its change record, which
`sig_publish` clears for a write by anything else, so the check does not mark
the readers twice. A record that a member's evaluation opened (a function it
calls writing what it reads) notes the member (`comb_writer`), and its check
marks every reader but that one: like a process that waits again after its
body, a member does not see its own changes. A marked member joins the queue
of its rank, a ring with room for every member of the rank (a member is
queued once), under a bitmap and one summary level over the ranks. Each
reader names its member's rank, and a fanout carries a copy of its first
reader in the line its stores read for the plain-store rule, so a write
with one reader reads no reader table and one with none costs its store one
test; the carrier, an
unregistered runtime process, evaluates them in its turn, the settle pass,
lowest rank first and in marking order within a rank, and
`run_region_queue(Active)` takes it before the Active queue whenever
`g.comb.ready` is set. Each evaluation consumes one zero-delay pass and resets
the loop budget, and the pass ends with the ordinary check and net deferral.
Members start at their spawn position through start tokens (`llg_comb_start`,
T0-D2), and each start draws and drops the member's static-process seed
(`rng_seed_static_named`; a continuous assignment is a static process, Annex
P, 18.14.1), so the static processes created after it keep their seeds; until
the first Active queue of the run has emptied (`g.comb.hold`, ended by an
Inactive callback) a mark queues the carrier behind the starts still queued
instead of running first. The plain-store rule lives in one place
(`plain_store_rule`, `plain_store_learn` and `plain_store_consumers`, with
`comb_plain` and `comb_plain_store` for members, "Stores" in
`combinational.c`): the NBA commit of a shadow whose target has no row takes
it with no reader to mark, one whose row has only the members' subscription
with its readers (`comb_commit_store`), and another writer that stores into storage only
members read would register its targets as outputs and take the same calls
instead of a rule of its own, `comb_plain_store` then being the dirty mark
that triggers the settle pass from any region (`g.comb.ready` makes `region_pending(Active)`
true, so the scheduler returns to the Active region and runs the pass first).
A plain net group (every bit has one strong, undelayed driver, SB-D6) has no
driver slot: its drivers store their bits into `resolved` through
`llg_net_store_bits_v` (a value of at most 64 bits as its words) and
`llg_net_store_bits` (a descriptor) at the select's low bit, which may place
the bits partly or wholly outside the net, keeping only those inside
(IEEE 1800-2009 11.5.1; "Plain groups" in `combinational.c`), or through
`llg_net_store_in_v` and `llg_net_store_in`, the same stores without that
window for bits the emitter places wholly inside the net. They take the
same rule for a part (`comb_plain_part`, marking only the readers of the
changed bits, by a word mask for a narrow part), set a narrow part in the
words of `resolved` where no B plane appears or goes, publish the part
otherwise (`sig_write_range`, or `LLG_COMB_PUBLISH` for a writer that is no
member) and refresh the alias parts that read it. Statistics count members as processes;
a release through VPI marks the member of a `LLG_REDRIVE_MEMBER` row. Members
never appear as threads, so a model with the VPI catalog keeps its procedures
processes ([trade-offs](../../../../docs/sim_performance_tradeoffs.md#combinational-members)).

Clock domains (decision T1-D16, `domains.c`): the model arms the event
control of each plain clocked process with `llg_domain_join_edge`,
`llg_domain_join_any` or `llg_domain_join_any_events` in place of the ordinary
arm (the rule is in `src/sim/execution/readme.md`), and the members that arm
one event list, by storage address, edge and order, wait as one process.
Every other process runs the ordinary arms, unchanged, and all domain code is
out of line: a turn's functions are `LLG_WARM` and `LLG_NOINLINE`, the rest
`LLG_OUTLYING` ([code placement](../readme.md#code-placement)), so a model
without members keeps the code and the layout of its hot paths. The first member of a list to arm (at its first turn: members are
the `always @(e) s` procedures T0-D2 starts first, so before any write of the
run) creates the domain (`domain_create`, indexed by the first signal in
`g.domains.index`) and its carrier: an unregistered process record like a
delayed-call carrier, whose root frame names the domain and whose wait is the
list's ordinary `W_EVENTS_INLINE` or `W_EVENTS` wait, registered by
`register_wait` in the carrier's name (a second registration path would take
the subscription code out of `register_wait`, which every wait runs).
That wait stays registered (`domain_state` `LLG_DOMAIN_ARMED`/
`LLG_DOMAIN_WOKEN`, the serial rule, subscriptions asleep from the wake to
the re-arm; `wake_proc_at` hands the carrier's wake to `domain_wake` on a
branch every other process passes), and its subscriptions stand behind every
subscriber that registers at the head and in front of the combinational
members' subscription (`comb_subscriptions_gather`), so a member's store into
a storage the domain waits on publishes (`comb_plain` sees another
subscriber first). Members join in spawn order
(`domain_join`). When the list fires, `domain_wake` queues the carrier once in
the Active region; its turn (`domain_run`) runs the turn of each member it
woke as `run_region_queue` runs a process turn: current process, last process
name, one pass of the zero-delay limit per member (the carrier's counts for
the first), the check that ends the turn, and retirement of a member that
ended. The member list holds each member's name beside its record, and
while a member runs, the turn requests the first line of the root frame of
the member `LLG_DOMAIN_PREFETCH_DISTANCE` places ahead (`LLG_PREFETCH`, a
hint that changes nothing the turn does). A member arms only once, joining;
each turn resumes it at that arm, and it ends the turn at the end of its
statement with `LLG_CO_SUSPEND_AT` of the arm's resume point, so a turn is
one call of its body: no arm, no status change (a member stays in the
Active region and waiting from its join on; only a process handle reads the
status, and a member has none another process could hold) and no waiter.
The carrier takes the snapshots again and arms once every member has run. A
member that ends leaves its domain in that turn, before it is released (`unregister_proc`
stops with an internal error otherwise). With `LLG_CO_DEBUG` a member registers no wait of its own
(`register_wait`; the qualification admits no statement that waits, so the
check stays out of release builds), and a member's turn must wake no process
and leave no change record open at the re-arm
([trade-offs](../../../../docs/sim_performance_tradeoffs.md#clock-domains)).

Idle member turns (`simulator.skip_idle`, domains.c "Skipping idle turns",
where the rule and the tunables are): the model reserves room for every read
set at start (`llg_domain_skip_reserve`), a member the model may skip names
its read set before it joins (`llg_domain_skip_reads`), and the turn of a
domain with such a member goes through `domain_run_skipping`, which leaves it
to `domain_run` while none of its members probes or is subscribed. The skip
state stands at the end of the runtime state (`g.domain_skips`), so that no
scheduler field moves with it. At the first such
turn (every member has joined) `domain_skip_build` gives each storage named a
domain reader entry (`llg_comb_reader_t` in `g.domain_skips.readers`, reader index
= skip id) on its combinational fanout, or on a fanout of its own whose
subscription stands at the row's tail without the row's `comb` flag while one
of its readers is subscribed (`domain_fanout_link`; a storage no subscribed
member reads keeps no row and its plain stores). The readers and the count of
subscribed ones stand beside the fanouts (by `domain_fanout_index`), so a
fanout keeps its size; while one is subscribed, the fanout's
`LLG_COMB_DOMAIN_READERS` bit makes the marking walks of `combinational.c`
(`comb_mark_readers*`) end with `domain_mark_readers*`, so every path that marks combinational readers (publication, plain stores,
nonblocking commits) also sets a reader's `run` flag. A subscribed member
whose flag is clear skips its turn; one that runs clears it first, and a
turn that holds a shadow or queues an update (`g.nba_sequence` moved) sets it
again. Members probe unsubscribed, subscribe when enough turns were idle and
park when they skip too little, with a per-domain retry at a fixed interval;
a skipped turn reads only the member's state byte (`skip_state`) and still
takes its zero-delay pass and its process name, and a run with a process step
limit skips nothing. An array a member reads is named by its contents marker,
whose record every changed cell fires, or cell by cell. With `LLG_CO_DEBUG`
the turn a member would skip runs and must leave the member in place, hold or queue nothing and mark nothing
(`domain_skip_oracle`); test builds may set the tunables and
`LLG_DOMAIN_SKIP_REPORT` (`tests/sim_domains.rs`).

Waiters see a change at a check, not at each write (T1-D11, `dependencies.c`
"Checks"). During a process turn and an NBA commit (`change_defer_active`) the
first write of a storage something waits on opens one change record
(`llg_change_t`) on its wait-source row: the value before, and a cursor at
the head of the subscriber list, so waiters armed later are not in its range.
A waited marker bound to the storage, or the contents marker of its array,
gets a marker record, and the storage a record of its own that fires it
(`change_route_markers`, one pass over the bindings). Bindings are indexed by
storage, with the key beside each index entry (`dependency_key_head`), and a
filter of one bit per hash beside the index answers nearly every write of
storage without bindings from one word (`llg_address_filter_t`, also in front
of the wait-source, clocking history and address indexes); their walk
order, which marker toggles and so wakes follow, is fixed by the index's
growth rule (`dependency_index_reserve`). A storage with no row
has no waiter to walk at its check, so its record is rowless
(`LLG_CHANGE_ROWLESS`): no row is created for it. A rowless record is found
again through the storage's clocking history entry (the record of a clock
descriptor registered for edge history that nothing else observes; see
[control](control.md)) or through a marker
record it opened (`owner`, `change_find_unrowed`). Later writes find the
record and pay nothing more. `change_check` settles every record, storage records before
marker records (a contents marker is shared by its array's cells). The record
of a cell registered with `llg_cells_settle_late` (a cell that waits name one
by one) settles in two parts: with the storage records, what the cell's own
record ran when per-cell markers stood for its waiters (clocking history,
clock consumers, its markers, switch controls, VPI value-change callbacks);
with the marker records, in opening order, its waiters and force
expressions, which those markers woke there. All of this happens at the
end of the turn, after the NBA batch, before prints and random calls, and
after `force`/`release`, whose target publishes at once: a record whose value
equals its before value is dropped; otherwise clocking history, sampled
clocks, assertion clocks, waiters and bound markers run as one publication
(`sig_settle`). A marker's check runs the marker's whole publication
(`sig_publish` with the record's cursor). Storage nothing observes opens no
record. A `disable iff` condition is a hidden one-bit signal that codegen
writes from a process sensitive to what the condition reads, so it is
evaluated after the check that woke it, with the values current then, and
publishes once per run of that process; its row carries a value watch, and
`value_watch_notify` hands the publication to
`assertion_disable_signal_changed`. A live force expression counts itself
on the rows of what it reads (`force_reads`, and `checks`, which counts
every consumer that runs at the check), so `change_begin` opens a record
for them and `sig_settle`/`real_settle` call `check_consumers_changed` at
the check, after the waiters, which evaluates it again
(`force_dependency_changed`); a switch control watch counts itself the same
way and the check updates its switches (`switch_controls_changed`), and so
does a row's value watch with a VPI value-change callback
(`llg_value_watch_add_at_check`, `value_watch_checked`, last); coverage
and `disable iff` watches still see each write (`value_watch_notify`). The check
that ends a process turn runs before net deferral ends, so the net updates it
makes resolve with those of the turn. One waiter-less
subscription (`keep`) keeps a row alive for timing check terminals, switch
controls and force reads. Per-write consumers stay in `sig_publish`:
waveforms, monitors, abort conditions, coverage watches and timing checks,
and the AA-D6 gate, which a gate-at-write wait
latches at each write (`llg_wait_gate_at_write`, `payload.expression.gate_open`,
walked through `write_walkers`); moving one to the check means calling it
from `sig_settle` and counting what it observes in `wait_source_observed`.
Lowering drops a nonblocking update that a later one in the same process
turn overrides only where none of these per-write consumers can see it
(`codegen/lowering/statements/nba_merge.rs`), and the static nonblocking
shadows (above) never write a batch's intermediate values, under the same
exclusions (`observed_storage`), so a new per-write consumer must be added
to them. Waveforms are not excluded by default: the
writer compares each end-of-step value with the last record (S47-D14), so
the dropped write leaves no trace; only the per-delta dump (`--wave-deltas`,
S47-D15) records each write and keeps every update. Ordered change logs (`llg_wait_changes`) also log per write.
Strings, container cells and reference markers publish per write, and so do
markers bound to an unwaited marker. The contents marker of a native record
(`llg_record_changed`, called after each statement that stores into a record a
wait observes, and by the commit of a located NBA that carries the marker,
`llg_nba_locate_marker`) follows the check instead: a waited marker gets a
marker record that fires once, and its waiters compare the values they read.
Both entry points and the tail of a located NBA's commit
(`nba_located_committed`) are `LLG_OUTLYING` (`llg_compiler.h`): only a model
that observes a record runs them, and they take no place among the functions
of the others. NBAs that mature from an earlier slot
commit and check before the NBAs issued in this slot (`g.nba_slot_sequence`).
Writes outside a turn publish at once. Records and freed wait-source rows are
pooled, so a storage written in every turn allocates nothing. A packed
storage of at most 64 bits whose row needs nothing of a record but the value
before, a cursor and a serial keeps a narrow record of one line from its
first record until the row is freed (`llg_change_narrow_t`, "Narrow records"
in `dependencies.c`): its first write in a turn stores the value's words, a
serial and the cursor and appends the record to `g.changes` (tagged entries),
and its check is a packed record's check with the same cursor and serial.
Bound markers, a contents marker, late cells, write walkers, value watches
and a rowless record to move keep the full record; a marker bound, an array
marked or a watch added while narrow records are open turns them into full
records in place, keeping their position, serial and value before. The model's
static storage finds its row without a hash: the model notes the extents of
its storage first in its storage defaults (`llg_storage_span`), and the row of
a key within their envelope sits in the slot of the key's address in a page
table (`g.row_links`, one slot per 8 bytes), set when the row is created and
cleared when it is freed; a page of slots is made when its first row is
linked, so only storage with rows costs memory. The rows of other keys, the
storage the runtime allocates (automatic, dynamic, class and sparse-array
storage), stay in the address index. An extent noted after rows exist moves
the rows it covers to their links at the next row creation
(`row_links_cover`). A static NBA
shadow keeps its target's row, or none, with the count it was found at
(`nba_shadow_row`). A freed row goes to the pool without its key, so a kept row
is the target's while it still names the target. No row stays right while no
row is created (`wait_source_inserts`), or, if the target is indexed and its
filter bit was clear, while the filter gains no bit (`wait_source_new_bits`): a waiter that
re-arms after each wake frees and creates its row on its own bit. The filter is
rebuilt once its set bits outnumber the rows by an eighth of the index; a new
runtime lifetime voids every kept state (`wait_source_lifetime`). A member's
store passes the row its fanout subscription keeps (`sig_write_at`). A marker that
toggles at once reuses the row lookup that found it unwaited
(`marker_toggle`), and on the compact backend a write of at most 64 bits
keeps plain copies of its values instead of a registered snapshot scope
(`sig_write_as`).

The step loop, each publication and each check run every time step, so their
code is laid out to touch few instruction-cache lines. A test of an optional
consumer (sampled values, monitors, assertions, clocking history and drives,
deferred triggers, region callbacks, inertial updates, delayed NBAs, strobes,
deferred assertion reports, marked arrays) is predicted absent
(`LLG_CO_UNLIKELY`/`LLG_CO_LIKELY`), so that the tests sit together and the
bodies behind the hot path; a body only some designs reach is out of line
(`LLG_OUTLYING`). The waiter walk (`publish_waiters_packed`) is one
out-of-line function shared by every settle and publication, with the waiter
lists and the rare waiter kinds in helpers of their own; the check settles a
packed storage record inline and every other kind out of line
(`change_settle_other`); and the step loop answers which regions hold work
from one word (below). A new consumer on these paths follows the same rule:
its test inline and predicted absent, its body out of line
([trade-offs](../../../../docs/sim_performance_tradeoffs.md#hot-paths-on-few-cache-lines)).

A publication of a model with concurrent assertions or sampled-value edge
clocks looks its signal up in `g.clock_signals` (`clock_consumers_changed`):
the record of a clock signal (`llg_clock_signal_t`) lists the sampled-value
clocks on it and the assertions it clocks, leading or extra, by position in
registration order, so a signal that clocks nothing costs one probe and an
edge visits only what it clocks, in the order the walk over every assertion
had (`assertion_clock_signal_changed`, `sampled_domain_clock_signal_changed`);
a change that is none of the edges its assertions take (`assertion_edges`)
visits none. Each assertion an edge reaches is marked (`g.assertion_marks`,
one bit per position, and `g.assertion_mark_words`, one bit per nonzero word),
and an Observed pass visits the marked assertions in registration order, the
order of the former walk over every assertion; the Preponed step clears what
a stopped pass left. An assertion with global clocking future functions stays
marked, and one whose procedural instance matures is marked for that pass. A
visit of an unmarked assertion would do nothing (`assertion_marks_check`
under `LLG_CO_DEBUG`). Sampled records are found the same way
(`g.sampled_index`). The fields the
assertion walk reads
before it acts form a 64-byte hot part per assertion (`llg_assertion_hot_t`:
leading clock and edge, `disable iff` signal, clock gate, extra clocks, kind,
enable and expect state, accept/reject control, whether its engine takes
clock events, and a predicate assertion's pending edge), and the hot parts of
all assertions are one cache-line-aligned array in registration order
(`g.assertion_hot`) that only registration grows; the record keeps the rest
and points at its hot part, so code that holds a record reads a moved field
through `assertion->hot`. So the clock walk reads and writes no record. The
records are laid out in registration order on line boundaries in blocks that
only cleanup frees, with the fields an Observed visit of a predicate
assertion reads in their first two lines, and the attempts of predicate
assertions are reused through a free list. Predicate assertions that a model
evaluates per clock edge in generated code are members of a batch
(`llg_assertion_register_batches`, one per leading clock edge, whose member
positions the runtime fills as the members' rows register): the clock signal record
lists its batches, and an edge sets the edge bit in the state byte of each
member that is enabled or has attempts (`g.assertion_state`, one byte per
position, which mirrors the member's enable state and attempts through every
control and result), with no mark and no hot-part access. Before the marked
walk, the Observed pass runs each pending batch's chunk functions
(`assertion_batches_run`); they count vacuous successes and pass the
predicate values of every other result to the member's record
(`llg_assertion_batch_values`), which marks it, and the visit reads them.
`assertion_batches_check` verifies the state bytes under `LLG_CO_DEBUG`
([trade-offs](../../../../docs/sim_performance_tradeoffs.md#predicate-assertions-evaluated-per-clock-edge)).
A member whose quiet outcome its chunk settles keeps it until an input it
reads changes (`llg_assertion_register_inputs`; [contract](control.md)), and
a chunk with no unsettled member that has an edge is not called
([trade-offs](../../../../docs/sim_performance_tradeoffs.md#settled-batch-members)).
A write evaluates asynchronous `accept_on`/`reject_on` controls
(`assertion_abort_condition_changed`) only of the assertions linked into
`g.async_aborts` at registration, and the Observed set enters the assertion
pass (`run_concurrent_assertions`) only while an assertion is registered or
assertion events are queued
([trade-offs](../../../../docs/sim_performance_tradeoffs.md#concurrent-assertion-hot-parts)).

A force part's target may be an array cell (a dense element, a lazily
allocated cell of a sparse array, a record leaf or a column cell) that the
generated code finds when the force or release executes; an invalid index
gives a NULL target, which `llg_force_expr_parts` and `llg_release_parts`
drop (`force_present_parts`). Writes that bypass `llg_ba` keep the forced
bits of their cell: an NBA commit and `llg_store_unpublished` write only the
unforced bits (`force_write_unforced`), and whole-array publication of a
sparse array merges them back into the new value
(`fixed_publication_keep_forced`). These helpers are `LLG_OUTLYING`; a write
pays only the `g.forces_active` test (the count of active force entries,
zero again once every force is released) unless something is forced.

A release of a variable ends in `redrive`: the model's const
`llg_redrive_table_t` (`llg_redrives_register`) names each continuous
driver of a releasable variable, as flat per-row arrays and classes of rows
of one shape (`llg_redrive_class_t`). The rows of the released cell that
are data act in place with ordinary blocking writes for every release: a
copy of the source, a constant from its limbs (into a bit range of the
cell for a constant part, bit, member or element select), or for a delayed driver the
committed value of its inertial records (`inertial_redrive`, CS-D5; a
record of a selected driver of a variable notes its bit range once, when it
is created, in fields that fill alignment padding). A `release` statement
(`llg_release_parts`, `llg_release_real`) also runs the row's function in
place (CS-D3; with the instance record of a shared body), and so does every
release for a run-once driver's row (`LLG_REDRIVE_RUN_ONCE`). A release through
VPI (`llg_release_parts_scheduled`, `llg_release_real_scheduled`) instead
wakes the driver process a row names by root descriptor and instance record
(`redrive_wake`, a registry scan), like a change of a value it waits on
(CS-D4). The first release of a run sorts row numbers by storage address
into the model's scratch array (keyed arrays are asked through
`fixed_array_owns`); a per-row busy flag makes a release from inside a
driver's own evaluation leave the value to that driver. Table and scratch
are the model's static storage and nothing else reads them: a run without a
release pays the registration only, nothing is freed or reset at the end of
a run, and the table stays for final procedures.

Future NBAs own values and retained destinations after issuers finish, and can
advance time without a process waiter. Masked writes merge into current storage.
A queued update (`llg_nba_t`, `storage.c`) is a header every kind has (queue
links, time, sequence, region, kind, locator, value-scope pin, packed value)
and the payload of its kind in a union: `kind` alone selects what the commit,
the release and the collector's trace read. A mask, rare, is held out of line.
A committed record, its payload released, waits in a pool for the next update
(`nba_take`); the records that stayed in the pool for a whole trim window of
`LLG_NBA_POOL_TRIM_STEPS` time steps go back to the allocator when it ends
(`nba_pool_trim`), so the records, open and pooled, never outnumber the most
open at once within the current and the previous window, and a burst's
records are freed two windows after it.
Tagged-member NBAs own a copy of their tag checks and re-check the target's tags
at commit; a mismatch reports a runtime error and stores nothing.
Inertial sites own pending Active events: changed pending values cancel, unchanged
values retain deadlines, return-to-current cancels without replacement. Driver
delay selection: `inertial_transition_ticks` comment (`nets.c`). A net delay keeps one
record for the whole resolved vector, or one per separately driven part
(`segment_lsb`/`segment_records`), and the new value of the record's least
significant bit selects the delay (`net_delay_ticks`, S2-D3); a runtime-valued
net delay (`net_delayed == 2`) takes the whole-value vector rule instead (S2-D9). A driven
delayed net or path destination starts X with a strong-X strength view
(`llg_net_start_unknown`, S2-D10) and reaches its resolved value through its
delay. An undelayed driven wire, wand or wor holds X (strong-X view) on its
driven bits (`llg_net_start_driven`, T0-D3) until the first write of a
driver covering them (`unsettled`; one byte test per write). With several
drivers, `start_pending` keeps one bit per still-unwritten driven bit; while
it is set every write resolves the whole net and those bits stay X (StX), so
one driver's first write never exposes another driver's bits as z. A write
covers the whole net, a selected write its range, an alias write its mapped
bits and `llg_net_write_driven` (startup fills) its non-z bits. A
runtime-valued net delay is the generated updater's store into
`propagation_rise/fall/turn_off`; each later publication reads those fields and
pending records keep their times. Reset
model handles before freeing driver storage; reinitialization discards pending
events. Zero-delay drivers drain Active. A VPI value put to a net
(`llg_net_t.overridden`) holds until a driver changes, which then resolves the
whole net, not only the changed driver's range (38.34). Deferred multi-slot net
resolution (S2-D11):
"Deferred net updates" comment in `nets.c` (`llg_net_defer`,
`deferred_slot`); the leading `silent_slots` of a bit-level group (members that
no write targets) do not count as drivers there, and a write to one clears
them. The inertial updates due at one time and region commit as one batch
(`commit_inertial_batch`) and defer the same way: a net publishes once per
batch, with every driver update due then (a switch network is solved once at
its end too), so drivers released together leave no intermediate value on a
net they share (SB-D4; the order of same-time update events is open, 4.7). A delayed driver of a constant part of a net slot
(`llg_inertial_part_net`) keeps only those bits. Other writes outside a
process turn (startup, callbacks) resolve at once. Generated nets provide exact-size
driver interval nodes and overlap scratch storage. A net with one driver that
can drive both values on a wire, wand or wor net takes that driver's bits as
they are, without collecting or resolving (`llg_net_single_driver`, compact
backend); a pull or supply net and a driver with a highz strength still
resolve. Published bits of at most 64 need no registered owner there, as in
`sig_write_as`. Selected writes replace their
previous interval, release it to Z when a selector moves, and resolve/publish only
the union of old and new ranges against overlapping drivers; a selected driver
that turns off over exactly its range keeps its interval node (Z adds no drive).
A ranged publication refreshes only the alias parts that read the changed bits
(`llg_net_alias_refresh_range`): a net with `LLG_NET_ALIAS_SPAN_MIN` or more
alias entries finds them through `llg_net_alias_span`, a sorted span array
walked as an implicit search tree, built on demand and invalidated by every
bind; fewer entries are all refreshed, in bind order. Keep full-net waiter
identity and notification behavior. Pending delayed drivers start X, not driverless
Z. Fixed-array delayed sites retain per-element identity.

## Switches, module paths, timing checks and SDF

Pass-switch networks (`scheduler/switches.c`, ADV-005) are model-lifetime
state built by `llg_switches_start` from the generated node and switch
tables: CSR adjacency, per-net member lists (`llg_net_t.switch_net`, NULL for
every other net, so unswitched nets pay one pointer test) and four strength
levels per node (strongest known/possible 0 and 1). A driver-slot commit,
force or release of a member net marks its nodes dirty and queues the net
instead of resolving it; `llg_switch_control` marks a switch's ends. Direct
controls (`llg_switch_controls_start`) watch their signals' storage through a
waiter-less wait-source subscription (`llg_wait_source.switches`, counted in
`checks`); the check that sees a change (T1-D11) compares the stored words with a per-signal shadow and
updates only the switches of changed bits. Each node's adjacency lists its
non-off switches first (`n_active`, swapped in O(1) on a state change), so a
solve never visits off switches. A flush round that a publication re-dirties
counts against the zero-delay guard (`LLG_ZERO_LOOP_LIMIT`). The
solve of a dirty dynamic component (nodes joined by switches that are not
off) is an 8-bucket strongest-first propagation: `tran*` keeps strength
except supply to strong, `rtran*` uses Table 28-8, an unknown switch passes
possible levels only (the union of A5-D1), a level leaves a node only if no
stronger opposite known level holds it (A5-D2), and a forced bit is a fixed
strong source (A5-D3). In a network with a wired net, nets that `tran`/`rtran`
join form static wired groups (A5-D7): there an equal dominant known level
(0 for wand, 1 for wor) also holds the other value, whose items wait until
the rest of their level is taken, and the result uses the wired hull. Each node entry rises at most once, so a solve is
O(nodes + switches) with no iteration cap. Changed nets republish in queue
order through `llg_net_resolve`, whose compute and strength paths overlay the
member bits with the network result. Inside a process turn the solve waits for
the region drain like S2-D11 (`llg_net_flush_deferred` flushes it); the first
solve waits for the first region that may update nets (T0-D2).

Module paths (`llg_module_path_set_t`, one per instance with paths) are laid
out by `llg_module_paths_layout` from an immutable per-module
`llg_module_path_template_t` (rows, destination paths, styles, limits,
condition evaluator) plus the instance's source and destination references,
copying the template rows and limits into the model's writable pools in set
order (SDF annotation then edits those copies). The set's `condition_context`
is passed to its condition evaluator, so one evaluator serves every instance.
They borrow the model's source storage and own, between `llg_module_paths_start`
and `llg_rt_cleanup`, a last value per source and a last-change time per
source bit. A bound destination net (`llg_net_t.path_dest`, NULL otherwise, so
undelayed nets keep their single flag test) always has `propagation_enabled`
and per-bit path-stage records (`propagation_bits`): `llg_net_propagate_paths`
first refreshes the stamps (order-independent within a slot), then schedules
each changed bit at `max(now, latest input time + smallest path delay)` over
the enabled paths whose input time is latest (A7-D1, A8-D1): conditions come
from the set's generated evaluator, read lazily once per publication; edge
paths use per-bit rise/fall stamps (allocated only for sets with edge paths);
an `ifnone` path yields to an active path of its group. `path_bit_schedule`
then filters pulses (30.7): a transition is timed once, from the last
scheduled value, and keeps that time when the update before it is cancelled
or rejected (CS-D1); the record's pending event is the head and further
events live in its `llg_path_queue_t` (allocated on the first passed or
x-filtered overlap, freed at cleanup); reject/error limits come from the path's
`limits` table or the `llg_module_paths_configure` percentages; styles from
the destination flags or the configured overrides. With default limits no
queue is allocated and the stage is the ADV-007 inertial update.
`commit_inertial` promotes the next queued event after a path-stage commit; a
force clears the queue. A matured path stage publishes directly, or, on a net with a
net delay (`net_delayed`), feeds the net-delay stage above, so the net delay
adds to the path delay. Delay tables
and limit tables are writable for annotation; `llg_net_path_pending` and
`llg_net_path_event` report scheduled path events. A force or release resynchronizes the propagation records'
committed values (`llg_net_propagation_sync`), so the next delayed
transition starts from the published value.

Timing check sets (`scheduler/timing_checks.c`, `llg_timing_check_set_t`, one
per instance with checks) are laid out the same way by
`llg_timing_checks_layout` from an `llg_timing_template_t` (terminals, checks,
delayed-signal lines, condition evaluator) plus the instance's terminal,
notifier and line-net references and `condition_context`. They borrow the
model's terminal storage and own, between
`llg_timing_checks_start` and `llg_rt_cleanup`, a 0/1/x state per terminal
bit, per-step transition masks, condition values and notifier flags; each
check row keeps its timestamps (0 is none: time-0 transitions never count,
A9-D3), the delays of the stamped transitions and `$nochange`/skew window
state. The watch/doorbell/step flow is the `timing_checks.c` header comment
(doorbell: `llg_timing_checks_doorbell`). Details it leaves out: transitions
treat z as x and x<->z as none; delayed signals (`llg_timing_line_t`) cancel a
pending transition that a new one lands before, use one Active-region callback
for the earliest due transition and write through the line's net driver slot
or as a variable; conditions evaluate lazily once per set; rows reading a
changed terminal run in check order with limits adjusted by the stamped delays;
reports print undelayed times on stderr unless `llg_timing_checks_configure(0)`;
each violated notifier toggles once per step with `llg_ba`. Skew windows live
in one heap (stale entries are skipped by deadline);
`llg_timing_check_limits_changed` re-arms them after an annotation.
Limits are writable for annotation; steady-state steps allocate nothing
(deferred `$nochange` data and pending delay transitions grow on demand).
A row flagged `LLG_TIMING_DISABLED` never reports; a report text may carry
`\003`/`\004` placeholders that print the row's current `limit`/`limit2`.
`llg_timing_violation_hook` installs one function called after each report
with the set and check (VPI `cbTchkViolation`); it is NULL unless a callback
is registered, so a violation then costs one predicted branch.

SDF annotations (`llg_sdf_annotation_t`; model in the `scheduler/sdf.c`
header): `llg_sdf_apply` writes path delays and pulse limits (allocating a
path's limit table on first use, deriving limits from the configured pulse
percentages and clamping them to the delay), gate delay triples
(`llg_sdf_gate_delays`), interconnect load entries combined by the op's
INTERCONNECT_MIPD policy into the load's interconnect path (a
`llg_module_path_t` with `.interconnect`, whose input time is the current
time), and check limits; a set with annotated combined checks
(`llg_timing_pair_t`) is settled and its delayed-signal delays solved again
(the codegen settlement and Bellman-Ford solve), disabling rows whose window
is shorter than two units. Startup
annotations run in the storage defaults before the path sets, delayed nets
and timing checks start; `sdf_release` frees the allocated limit tables at
cleanup.
A path op flagged `LLG_SDF_KEEP_LIMITS` (VPI `vpi_put_delays` without
`pulsere_flag`) first materializes the path's limit table from the current
delays, so the new delays leave the pulse limits as they were (38.32);
`llg_module_path_pulse_limits` reads the limits a transition uses.

VPI module input port and intermodule path delays (decisions A20-D17,
A20-D18) reuse the SDF interconnect load. A port with an SDF load emitted at
codegen writes that load; otherwise `llg_sdf_port_load` builds, at the first
`vpi_put_delays`, a run-time stage on the port's net: one interconnect path
and load per bit (one entry for every source), the net's per-bit inertial
records and `propagation_enabled`, as a path stage built at codegen has.
Nets that already carry a path stage, switches or aliases get none (the
write is refused). `sdf_port_stages_release` restores and frees the stages
at cleanup, after the inertial drivers. A model that never writes a port
delay creates none, so it pays nothing.

`llg_gate_delays_refresh` keeps the writable delays of a primitive whose
delay is an expression of variables (VPI models only, two slots of
`llg_sdf_gate_delays`): the first slot holds the delays in use, the second
the expression values last seen; when the expressions give new values, both
take them, so a `vpi_put_delays` value lasts until an expression changes.

## Activations, waits and limits

End-of-run report: when no future event remains, the scheduler prints a
deadlock line if `g.wait_count` is nonzero and the plain end line otherwise.
Only waits of processes that can still finish count (`proc->deadlock_counted`,
set from `LLG_DESC_BLOCKABLE` in the root descriptor; see
[process ABI](../process_abi.md)). Permanent waiters (`always*`, continuous
assignments, gates, links, assertions) and runtime-owned processes such as
covergroup waiters stay out, since they are parked at the end of every run.
The counter is adjusted by the same add or subtract at each wait registration
and release, so the end check costs one compare and the hot path no branch.
Both lines go to stderr; the exit status and the final blocks are unchanged.

Opaque activation slots may hold event object identities, valid until model
teardown, or a parent coroutine's event handle address for a synchronous join.
Cancel joined children before releasing that parent frame. Detached event
captures own handle copies and never borrow a parent's handle address.
Waiters own snapshots/dependency lists. A suspended process's event-control
wait (`W_EVENTS*`, `W_EVENT`, `W_MIXED`, `W_EXPR`, and `W_DEPS` armed by
`llg_arm_event_dependencies`) withholds occurrences (`wait_held_by_suspension`)
while its snapshots stay current, so `resume()` resensitizes it (SV 9.7); wait
conditions, delays and other blocking calls keep a pending wake. Semaphore
and mailbox get/peek/put waiters are withdrawn from their FIFO on `suspend()`
(`wait_queue_withdraw`) so keys, messages and space stay with other waiters,
and `resume()` re-queues them at the tail and services the queue
(`wait_queue_rejoin`); the registration and payload stay live for kill and
teardown. A fork branch whose whole body is one named block exits it with
`llg_activation_exit_terminal`; if a disable ended the block, `proc_complete`
records `KILLED` instead of `FINISHED` (`disabled_whole`, SV 9.7). A
process-evaluated plan marks its wait with `llg_wait_refresh_on_resume`, and a
withheld occurrence wakes it on resume with `llg_wait_refreshed()` set so it
re-arms its values without detecting a change. Packed edges use LSB, including 0→X/Z and
X/Z→1 posedges (negedge mirrored); real changes compare IEEE bits, including signed
zero and changed NaN payloads. `iff` executes at trigger. Event lists register
atomically, not as sequential waits. Wake/disable/teardown unregister every event
and free captures. Empty-dependency waits suspend without polling. Selected-prefix
wait masks ignore unrelated bits; evaluated callbacks remain read-only/effect-free.
Postponed display evaluators run with `private_evaluation`: packed, real and
fixed-array stores (lowering admits only helper-owned storage) apply without
publication; any other read-only-region write still fails. Event objects keep a
monotonic `trigger_count`; `llg_force_source_active` and
`llg_spawn_detached_with_frame` (no fork group, inherits origin) serve
process-evaluated effectful helpers.

Zero-time limits (`LLG_ZERO_LOOP_LIMIT`, `LLG_PROCESS_STEP_LIMIT`, alias,
validation): `llg_rt.h` header comment. Explicitly setting the region limit also
supplies an otherwise unset process limit; cooperative checks are source-located.
A generated check tests one flag that initialization sets when the process limit
is finite, so a run without a limit makes no call and counts no step
([process ABI](../process_abi.md)). Registries/queues grow with checked allocation, not historical fixed
ceilings; preserve stable identities across growth, reset grown event storage,
and reject `INT_MAX`/memory exhaustion without stale row pointers. `LLG_MAX_PROCS`: `llg_rt.h` comment.
