# ADV-020 fixtures: VPI symbol parity, multichannel descriptors, value arrays and callbacks

Each `<name>.sv` has a C application `<name>.c` that registers the system
tasks and functions the HDL calls. `tests/sim_feature_completion/adv_020.rs`
loads it as a run-time plugin (`LLG_VPI_PLUGIN`; on Windows a DLL linked
against a model import library) and, for `symbols`, also links it as a static
archive with `--dpi-lib` (every host, no import library), declares the calls
with `--define-system-task`, and compares stdout with `<name>.out` in both
optimizer modes on the legacy, compact/portable and compact/GMP value
backends. Clause numbers are IEEE 1800-2009; line numbers refer to
`SystemVerilog-1800-2009.txt`.

The expected outputs were derived by hand from the rules below and then
checked against a run; no line was accepted only because the run printed it.

Every check reads the `vpi_chk_error` level of the routine it tests before
any other VPI call, because 38.2 (L61808) says the error "status shall be
reset by any VPI routine call except vpi_chk_error()". Level 3 is `vpiError`.

## symbols (A01 groundwork)

`symbols.c` builds a table with the address of each of the 41 routines of the
Annex K `vpi_user.h` listing (L75839-L75974, from `vpi_register_cb` to
`vpi_handle_by_multi_index`) and of `vpi_register_assertion_cb`, the routine
the Annex M `sv_vpi_user.h` listing declares (L76835). Taking an address makes
the loader resolve the symbol when the plugin loads, and makes the static link
resolve it, so the first line `routines: 42 of 42 resolved` is printed only
when the model defines every routine.

`vpi_vprintf` and `vpi_flush` are also called, so they do not rest on symbol
presence alone: `vpi_vprintf("vprintf %d %s\n", ap)` with the started
arguments 42 and `"ok"` prints `vprintf 42 ok` and a newline and returns 14,
the number of characters written (38.41, L65449 and L65462: "Returns: PLI_INT32 The number of
characters written." and "This routine performs the same function as
vpi_printf(), except that varargs have already been started."), and
`vpi_flush()` returns 0 (38.5, L62019 and L62026: "0 if successful; nonzero if
unsuccessful." and "The routine vpi_flush() shall flush the output buffers
for the simulator's output channel and current log file."), both with level
0.

The routines llg does not provide yet return their failure value and leave
level 3 with code `LLG_VPI_UNSUPPORTED` and a message naming the routine:

- `vpi_handle_multi(vpiPort, ...)` returns NULL with `LLG_VPI_RELATION`
  (38.22, L63418-L63419: it returns "a handle to an object of type
  vpiInterModPath"; llg has no `vpiPortInst` objects, decision A20-D18).
- `vpi_get_delays`/`vpi_put_delays` on a module return nothing, with
  `LLG_VPI_UNSUPPORTED` and a message naming the objects that have delays
  (a module has none; 37.3.4, L57417-L57419). The
  application's delay record and its `da` array are left as they were
  (`da=same no_of_delays=1 time_type=2 low=77`, where 2 is `vpiSimTime`).
  `delays.c` covers the objects that have delays.
- `vpi_get_data` returns 0 (38.9, L62169-L62170: "The return value shall be
  the number of bytes retrieved. On a failure, the return value shall be 0.")
  and `vpi_put_data` returns 0 (38.31, L63792-L63793: "The return value shall
  be the number of bytes written. A zero shall be returned if an error is
  detected."); the buffer still reads `abc`.
- `vpi_register_assertion_cb` is supported (ADV-017); here it is given the
  module `tb`, not an assertion, so it returns NULL with code
  `LLG_VPI_CALLBACK` (39.4.2: "If there were errors on placing the callback,
  a NULL handle is returned.", L65720) and never calls the callback.

The last line shows that the next routine clears the status (38.2): `vpi_get`
of `tb` returns `vpiModule` with level 0.

## mcd (38.24-38.29)

The design opens `adv020_hdl.txt` with `$fopen` as a multichannel descriptor
`m` and `adv020_fd.txt` as a file descriptor `fd` (bit 31 set), writes
`hdl 1` to `m`, then calls `$mcd(m, fd)`. Descriptors are shared with the
built-in tasks (38.27, L63632-L63635: "The mcd descriptor returned by
vpi_mcd_open() routine is compatible with the mcd descriptors returned from
the $fopen system function. The mcd descriptors returned from vpi_mcd_open()
and from $fopen may be shared between the built-in system tasks that use mcd
descriptors and the VPI routines that use mcd descriptors."). The exact bit
values are not printed; the checks print relations between them.

- **open.** `vpi_mcd_open("adv020_v1.txt")` returns a single new channel `a`
  (one bit, not bit 0, not bit 31; 21.3.1, L36606-L36607: "a single bit is
  set indicating which file is opened. The least significant bit (bit 0) of an
  mcd always refers to the standard output."). Opening the same name again
  returns `a`, and opening the name `$fopen` gave `m` returns `m` (38.27,
  L63639-L63641: "If the file has already been opened either by a previous
  call to vpi_mcd_open() or using $fopen in the SystemVerilog source code,
  then vpi_mcd_open() shall return the descriptor number."). The file open
  only as the descriptor `fd` returns 0 with level 3, because a file
  descriptor is not an mcd (decision A20-D1). NULL, the empty name and a path
  in a missing directory return 0 with level 3 ("shall return a 0 on error",
  L63639).
- **name.** `vpi_mcd_name` returns the name each file was opened with for `a`,
  `m` and `fd` (38.26, L63584-L63589: the name "of a file represented by a
  single-channel descriptor, cd ... The channel descriptor cd could be an fd
  file descriptor returned from $fopen ... or an mcd"), `stdout` for channel 1
  and `stderr` for the preopened descriptor `0x80000002` (21.3.1). Descriptor
  0, the two-channel `a|m`, an unopened channel and an unopened file
  descriptor are not single open files: NULL with level 3 ("On error, the
  routine shall return NULL.", L63585). The result is one buffer that the
  next call overwrites ("This routine shall overwrite the returned value on
  subsequent calls.", L63585-L63586): both pointers are equal and read the
  second name.
- **printf.** The routines return the number of characters of the formatted
  text (38.28, L63686: "The routine shall return the number of characters
  printed or return EOF if an error occurred."), once however many channels
  receive it: `to a\n` is 5, `to a and m\n` 11, `to channel 1\n` 13,
  `to channel 1 and a\n` 19, `partial\n` 8, the 700-character line 700,
  `v=abc 7\n` (through `vpi_mcd_vprintf`, 38.29) 8, the empty text 0.
  Channel 1 is the standard output, so `to channel 1` and
  `to channel 1 and a` appear in stdout between the report lines. Descriptor
  0, an unopened channel and `fd` print nothing and return EOF (-1) with
  level 3 (38.28, L63678-L63679: "vpi_mcd_printf() shall not write to a file
  represented by an fd file descriptor"); a NULL format is EOF with level 3.
  `a|unopened` writes `partial` to `a`, returns 8 and leaves level 3 for the
  unopened channel, as `$fdisplay` reaches the open channels of a descriptor
  and reports the others (decision S25-D7).
- **flush.** 0 for `a` and `1|a` (38.25, L63543: "0 if successful; nonzero if
  unsuccessful."); 0 without an error for descriptor 0, which names nothing
  to flush (decision A20-D4); 1 with level 3 for an unopened channel,
  `a|unopened` and `fd`.
- **close.** 38.24 (L63515-L63521): "On success, this routine shall return a
  0; on error, it shall return the mcd value of the unclosed channels. ...
  descriptor 1 is for the output channel of the tool that invoked the PLI
  application and the current log file". So `vpi_mcd_close(1)` returns 1 with
  level 3 and channel 1 still prints (`channel 1 is still open`, 24
  characters). Descriptor 0 closes nothing and returns 0 with level 3. An
  unopened channel and `fd` come back unclosed with level 3 (A20-D1); `fd`
  stays open, so the design's later `$fdisplay(fd, "fd still open")` reaches
  its file. `b|unopened` closes `b` (its line was written before) and returns
  the unopened bit; afterwards `b` has no name, does not print (EOF), comes
  back from a second close, and `1|b` comes back whole. A new
  `vpi_mcd_open` reuses `b`'s freed channel (llg allocates the lowest free
  channel) and closes with 0.
- **after `$fclose`.** `$after_close(m)` runs after the design wrote `hdl 2`
  and closed `m` and `fd`: `m` has no name and comes back from
  `vpi_mcd_close` with level 3; closing `a` succeeds with 0.
- **HDL on a VPI channel.** `$vopen` returns `vpi_mcd_open("adv020_v4.txt")`,
  the design writes to it with `$fdisplay` and closes it with `$fclose`.
- **files.** `$show_files` prints the files: `adv020_v1.txt` has the lines
  written to `a` in call order (the 700-character line summarized);
  `adv020_hdl.txt` has `hdl 1`, then `to a and m` from the VPI write, then
  `hdl 2`, because both sides write to the same channel in call order;
  `adv020_fd.txt` has the line the design wrote after `vpi_mcd_close(fd)`
  refused it; `adv020_v2.txt` has the line written before it closed;
  `adv020_v3.txt` is empty; `adv020_v4.txt` has the design's line.

## value_array (38.16, 38.35)

`value_array.c` (`$va_get`, then `$va_put`) reads and writes sections of the
design's unpacked arrays; the design prints the arrays after the puts.

- **Order.** 38.16 (L63066-L63071): "The array element values are retrieved
  consecutively in order of the fastest varying index (rightmost unpacked
  range of the array declaration), followed by more slowly varying indices
  accordingly until the number of elements (num) has been retrieved. Index
  values within each range are ordered from leftmost range value to
  rightmost. For example, elements of an array a[2:0][3:5] with index_p[0] =
  1 and index_p[1] = 4 would be retrieved in the order a[1][4], a[1][5],
  a[0][3], a[0][4], a[0][5]". The first get is that example: the five
  elements are `0x14`, `0x15` with bits 7:4 set to `z1x0` (A byte `65`, B
  byte `a0`), `0x03`, `0x04` and all-x, each with bits 41:40 set (top byte
  `03`). `iv [1:0]` from index 1 reads `iv[1]` then `iv[0]`.
- **Raw formats.** 38.16 (L62999-L63006): "Each array element occupies
  ngroups*2 bytes stored consecutively as A/B byte groups ... ngroups is
  computed given the array element size in bits (= elemBits) as follows: int
  ngroups = (elemBits + 7) / 8;" and (L63055-L63058) "the lsb of rawvals[0]
  and rawvals[ngroups] indicates the A and B value of the lsb (0th) bit of
  the first array element". The lines print each element's bytes most
  significant first. `vpiRawTwoStateVal` omits the B bytes (L63009-L63012);
  an x or z bit of the four-state `a` reads as 0 there (`65` becomes `45`,
  decision A20-D6).
- **Buffers.** 38.16 (L63073-L63079): "By default, array values shall be
  returned in memory allocated by VPI ... However, if the application sets the
  vpiUserAllocFlag in the value.flags field, the function will assume the
  calling application has set the value field to point to a buffer of
  sufficient size". With the flag the value pointer stays the application's
  buffer (`buffer=same`); without it the values are in simulator storage.
- **Formats.** `vpiVectorVal` gives `((elemBits + 31) / 32)` A/B word pairs
  per element (L63036-L63042; printed high word first); `vpiIntVal` the low 32
  bits with the element's sign (`b` is unsigned: 2049, 255, 291, 4095);
  `vpiShortIntVal` of byte and shortint elements and `vpiLongIntVal` of byte,
  shortint and longint elements, sign-extended (L63013-L63018); `vpiRealVal`
  and `vpiShortRealVal` of real and shortreal arrays; `vpiTimeVal` as
  `vpiSimTime` (type 2) high and low words (5000000000 is high 1, low
  705032704); the net array `n` reads its resolved values (`a/0` and `9/c` for
  `4'bxz01`).
- **Get errors.** Each leaves level 3 and a NULL value pointer (L63102-L63103:
  "If vpi_get_value_array() returns NULL for the value pointer in either case,
  it shall indicate that a VPI error has occurred"): a handle that is not an
  unpacked array (`tb.w`, the element `tb.a[0][3]`); an array of unpacked
  structures (L62951-L62952: "The elements of arrays are not allowed to be of
  an unpacked type themselves"); an index outside its range, a count of 0, a
  section past the end and a NULL `index_p` (decision A20-D5); a flag other
  than `vpiUserAllocFlag` (A20-D5); `vpiUserAllocFlag` with a NULL buffer;
  `vpiBinStrVal` (L63044: "All other formats not mentioned here are
  unsupported, and shall result in an error if requested"); and formats the
  text does not list for the element type (L63045-L63046): `vpiShortIntVal`
  or `vpiLongIntVal` of int elements, `vpiRealVal` of bit elements,
  `vpiShortRealVal` and `vpiIntVal` of real elements. A NULL `arrayvalue_p` is
  level 3.
- **Puts.** 38.35 (L64504-L64551) example: the five elements from `a[1][4]`
  take one to five low bytes of 1, the last with an x low byte, with
  `vpiPropagateOff` (`00000000001`, `00000000101`, `00000010101`,
  `00001010101`, `001010101xx`). `vpiOneValue` (L64476-L64477: "This flag set
  causes the function to apply only a single element value to the entire
  array section specified") writes `abc` to all of `b`; `b[1]` changed, but
  `vpiPropagateOff` (L64471-L64472: "This flag inhibits notification of the
  fanouts of the array that one or more values have changed") was set, so the
  `always @(b[1])` process did not run (`changes=0`, decision A20-D7). L64449-L64450: "If the vpiRawFourStateVal
  format is set for a 2-state array type, the bvalbits shall be ignored. If
  the vpiRawTwoStateVal format is specified for a 4-state array type, the
  bvalbits shall be assumed to be 0.": `b[2]` becomes `234`; `a[2][3]`
  becomes `201` (byte 5, bit 47, lies above bit 41). `vpiShortIntVal` puts to
  int elements (L64414-L64415: "appropriate only for arrays of
  vpiShortIntVar, vpiIntVar or vpiLongIntVar elements"): `iv[1]=-1`,
  `iv[0]=300`; `vpiLongIntVal` to longint, `vpiRealVal`, `vpiShortRealVal`,
  `vpiTimeVal` (high 1 is 4294967296) and `vpiVectorVal` (`ig[1]` takes a z
  low nibble) write their elements.
- **Put errors.** Level 3 and no element written: the net array `n` (decision
  A20-D8), the flags `vpiUserAllocFlag` and `vpiInertialDelay` (L64482:
  "Flags other than vpiPropagateOff, vpiOneValue, or vpiNoDelay (the default)
  specified shall be an error."), a NULL buffer, a section past the end (`b`
  still ends `234 abc`), `vpiShortIntVal` to byte elements, `vpiLongIntVal` to
  shortint elements (L64417-L64418: "appropriate for arrays of vpiLongIntVar
  elements"), an array of unpacked structures, a raw format to a real array
  and a NULL `arrayvalue_p`.

## force_callbacks (38.36.1)

`$watch` registers, in this order, `cbForce` and `cbRelease` with a NULL
object, `cbForce` on the part-select `tb.n[7:4]`, `cbRelease` on the net array
`tb.na`, `cbForce` on `tb.r` and `cbRelease` on `tb.n`, then tries `cbForce` on
the bit-select `tb.n[0]` and on the parameter `tb.P`, and registers `cbAssign`
(NULL object) and `cbDeassign` on `tb.v`, which are refused. Each callback prints its label, the
time, `vpiType` of its object, the full name of `vpiLhs` and the value in the
registered format.

- **Registration.** L64695-L64697: "For force and release callbacks, if this
  is set to NULL, every force and release shall generate a callback.";
  L64788-L64789: "It is illegal to attempt to place a callback for reason
  cbForce, cbRelease, or cbDisable on a variable bit-select." The bit-select
  and the parameter (never forced) are refused with level 3. `cbAssign` and
  `cbDeassign` are refused with level 3 and `LLG_VPI_UNSUPPORTED`: llg rejects
  procedural `assign`/`deassign` (unsupported by design), so such a record
  could never run (decision A20-D9).
- **Object and value.** L64780-L64783: "For cbForce, cbRelease, cbAssign, and
  cbDeassign callbacks, the object returned in the obj field shall be a handle
  to the force, release, assign, or deassign statement. The value field shall
  contain the resultant value of the left-hand expression. In the case of a
  release, the value field shall contain the value after the release has
  occurred." The object is `vpiForce` or `vpiRelease`; `vpiLhs` is the forced
  variable, net, select or net array element (`tb.na[1]`). A concatenation
  has no expression object in llg: `vpiLhs` is NULL with an error (`lhs=none
  (lhs error)`), and the value is the concatenation (`c3`).
- **Statements.** 10.6.2 (L13390-L13393): "When released, then if the
  variable is not driven by a continuous assignment ... the variable shall
  not immediately change value and shall maintain its current value until the
  next procedural assignment to the variable is executed."; (L13399-L13400)
  "When released, the net shall immediately be assigned the value determined
  by the drivers of the net." `force v = 8'h5a` (binary `01011010`);
  `release v` keeps the forced value `5a`; `force n = 8'hf0` also runs the
  `tb.n[7:4]` record, while `force n[3:0]` writes none of its bits and does
  not; `release n` gives the driven value `22` (the `tb.n` record asks for
  `vpiObjTypeVal`, a vector for an 8-bit net); `force r = 2.5` gives the real
  to `r-force` and, to the binary and hex records, the real truncated to a
  64-bit integer (decision S42-D9); `release na[1]` runs the `tb.na` record
  with the element's driven value 1. `force w = v + 8'd1` reports `5b`; the
  later write of `v` reevaluates the force without a callback, and `release w`
  reports the value it kept, `41` (decision A20-D9).
- **VPI forces.** `$vpi_force` forces and releases `tb.w` with `vpi_put_value`;
  no callback runs (A20-D9) and `w`, then `n`, keep 5.
- **Handle lifetime.** `$stale` reads `vpiType` of the last statement handle
  after its callback returned: level 3, the handle is gone. It then removes
  the NULL-object `cbForce` record, so the last `force v` runs no callback
  and the last `release v` runs only the `cbRelease` record.

## disable (38.36.1)

`$watch_disable` places `cbDisable` on the named block `tb.blk`, the named
fork `tb.fk`, the task `tb.work`, the inner block `tb.outer2.inner` and the
block `tb.selfb`, and tries a NULL object, the variable `tb.v`, the
bit-select `tb.v[0]` and the module `tb`, which are refused with level 3
(L64785-L64786: "For a cbDisable callback, obj shall be a handle to a system
task call, system function call, named begin, named fork, task, or function.").
`$inner`, called inside `tb.outer2.inner`, places one on its own call handle.

L64648-L64649: "cbDisable After a named block or task containing a system
task or system function has been disabled." The records run when `disable
blk` (time 1), `disable work` (3), `disable fk` (4) and the self-disable of
`selfb` (6) end their targets, with the registered object and a NULL value.
`disable blk` at time 2, when `blk` already ended, runs nothing.
`disable outer2` (5) ends the block enclosing the `$inner` call, so the call's
record runs, while the record on `tb.outer2.inner`, which `disable` did not
name, does not (decision A20-D10). No disabled block prints its message.

## delays (38.10, 38.32, 38.36.1)

`delays.c` reads and writes delays at the stages `$delays(n)` marks and
prints what the design does afterwards; every expected time follows from
the declared or written delays.

- Counts. 38.10 (L62269-L62279): "For primitive objects, the no_of_delays
  value shall be 2 or 3. For path delay objects, the no_of_delays value
  shall be 1, 2, 3, 6, or 12. For timing check objects, the no_of_delays
  value shall match the number of limits existing in the timing check."
  Stage 0 reads the path `(a => y) = (tpd, 4)` with each legal count, in
  the order of Table 30-2 (`path 12 ps` reads them as `vpiSimTime` ticks of
  1 ps), the primitive `gb` with 2 and 3, the
  undelayed `nb` as 0, the continuous assignment, and `$setup` and
  `$setuphold` with their limit counts; the undelayed net `y` reads 0;
  other counts, a suppressed time type and a missing array are `vpiError`
  (decisions A20-D12, A20-D14, A20-D19).
- Flags. `pulsere_flag` reads path reject and error limits (`3 3 3 4 4 4`:
  the default limits equal the delays) and primitive limits equal to the
  delays; `mtm_flag` repeats each value as min, typ and max (decision
  A20-D13).
- Writes. 38.32 (L63958-L63961): "The VPI routine vpi_put_delays() shall set
  the delays or timing limits of an object as indicated in the delay_p
  structure. [...] If only the delay changes and not the pulse limits, the
  pulse limits shall retain the values they had before the delays where
  altered." Writes go through the SDF annotation path (`llg_sdf_apply`):
  `put path 7 8` moves `y` to 37 and 48 with the limits still 3 and 4;
  `put gb mtm` writes the typical operand (5, 6), so `g` follows at 35 and
  46. In stage 1 an appended 1 gives 8 and 9; the 4 ns pulse at 82 passes
  the kept 4 ns reject limit (`y` at 90 and 95). Stage 2 writes the limits
  equal to the delays and the same pulse at 105 is rejected. Writes to
  `nb`, the continuous assignment, a negative path delay and primitive
  pulse limits are refused (decisions A20-D13, A20-D14).
- Timing checks. `$setup` reports a violation at 121 ns with limit 2; after
  `put setup 1` the 1 ns setup at 131 ns passes, after `append setup 2`
  (limit 3) the next one at 142 ns violates again. An append of -5 floors
  the limit at 0.
- `cbTchkViolation`. 38.36.1 (L65044-L65045): "For cbTchkViolation
  callbacks, the obj field shall be a handle to the timing check." A record
  with a NULL obj sees both violations (`violations=2`); one on
  `$setuphold` sees none (`one-check=0`); one on a net is refused
  (decision A20-D15).

## path_pairs (30.4.6, 37.35, 38.10, 38.32)

`path_pairs.sv` declares `(a, b, c *> y, z)`, `if (en) (d, e *> w)` and
`ifnone (d, e *> w)` in a cell with two instances; `path_pairs.sdf` annotates
three pairs of `tb.u`. 30.4.6 (L49866-L49868): "(a, b, c *> q1, q2) = 10;" "is
equivalent to the following six individual module path assignments:", so
every input and output pair is a path of its own (decision A19-D9).

- Order. The first pair of each declaration, then the other pairs of each
  declaration: `a$y`, `d$w` (`?`: the `if` path), `d$w` (`!`: the `ifnone`
  path), `a$z`, `b$y`, `b$z`, `c$y`, `c$z`, `e$w?`, `e$w!`.
- Annotation. `IOPATH b y`, `IOPATH c z` and `COND en (IOPATH e w)` change
  `b$y` to 11,12, `c$z` to 13,14 and `e$w?` to 15,16 in `tb.u` only; the
  other pairs read the declared 20,30, 4,5 and 6,7.
- Writes. `$pairs(1)` writes `a$y` = 1,2, `b$z` = 3,4, `d$w?` = 7,8 and
  `e$w!` = 9,10 and appends 5,6 to `c$z` (13 + 5 = 18, 14 + 6 = 20). Each
  measured round raises and drops one input at a time, so `y` and `z` (`z` is
  the parity) show the rise and fall delays of that input's two pairs, `w`
  those of the `if` paths (`en=1`) and the `ifnone` paths (`en=0`): the first
  round shows the annotated delays, the second the written ones, and no
  delay of an unwritten pair or of `tb.v` changes.
- Pulse limits. `$pairs(2)` writes 10 with reject limit 3 and error limit 6
  to `c$y`; `b$y` keeps 11 and 12 for all three. 30.7 (L50266-L50269): a pulse
  of 2 on `c` is rejected, one of 4 is an x from 3222 (3212 + 10) to 3226, one
  of 8 passes (3420 + 10 and 3428 + 10); the pulses on `b` (2, 4 and 8, all
  below 11) are rejected.

## path_edges (30.4.3, 32.4.1, 37.35)

`path_edges.sv` declares `(posedge a, b *> (y +: a))` and
`if (a) (negedge c, d *> (z -: c))`; three instances differ in the IOPATH
entries of `path_edges.sdf`. The edge is on the first input of a list
(decision A8-D10).

- VPI. The input terminals of `a$y` and `c$z` have `vpiPosedge` (13) and
  `vpiNegedge` (50), those of `b$y` and `d$z` `vpiNoEdge`.
- Annotation. `IOPATH (posedge a) y` changes `a$y`, `IOPATH b y` changes
  `b$y`; `IOPATH (posedge b) y`, `(negedge a) y` and `(posedge d) z` name no
  path and change nothing (`tb.v.b$y`, `tb.w.a$y` and `tb.w.d$z` keep their
  declared delays).
- Simulation. With a change of `b` at 401 and 601 `tb.u.y` moves after `b$y`
  (21 rise, 22 fall); the fall of `b` at 601 starts that path as the rise does.

## path_selects (30.4.2, 37.16, 37.35)

`path_selects.sv` has paths from indexed part-selects, a part-select, a bit and
a vector of two inputs. The terminal expression (`vpiExpr`) of an indexed
part-select is a `vpiIndexedPartSelect`, and the path is a `vpiPathTerm` of its
net: two of `a`, three of `b` and two of `y`.

## actions (38.36.3)

`actions.c` registers `cbError`, a `cbSignal` record for `SIGTERM` and, last,
`cbPLIError`, and tries the reasons llg does not raise. Every callback prints
its reason, label, time (`vpiSimTime` ticks of 1 ps, the default precision),
obj, index and the `vpi_chk_error` status it sees.

- **Actions.** 38.36.3 (L65003-L65004): "Actions are differentiated from
  features in that actions shall occur in all VPI-compliant tools", and
  (L65021-L65024) "cbError Simulation run-time error occurred / cbPLIError
  Simulation run-time error occurred in a PLI function call / cbTchkViolation
  Timing check error occurred / cbSignal A signal occurred". The three
  registrations return handles with level 0.
- **cbSignal index.** L65039-L65041: "set the reason field to cbSignal, and
  set the index field to one of the legal signals specified by the operating
  system. When this signal occurs, the simulator will trap the signal,
  proceed to a safe point (if possible), and then call the callback
  routine." Index 0 and -1 are not signals: NULL, level 3,
  `LLG_VPI_CALLBACK`. `$act_signal` raises `SIGTERM`; the record runs at the
  next VPI call (`vpi_printf("after raise")`, the safe point), with index
  `SIGTERM`, a NULL obj and no error status (decision A20-D20).
- **Refused reasons.** `cbStmt` (no statement hook), `cbAssign`/`cbDeassign`
  (no procedural assign, decision A20-D9), `cbUnresolvedSystf` (every call is
  resolved when the model is generated), the save and restart reasons, the
  reset and interactive reasons (decision A20-D11) return NULL with level 3
  and `LLG_VPI_UNSUPPORTED`; L65025-L65033 lists save, restart, interactive
  mode and unresolved system calls as "Examples of possible feature-related
  callbacks", which "might not exist in all VPI-compliant tools"
  (L65003-L65004); reset is such a feature too ($reset, Annex D.8). An unknown reason (999) is
  `LLG_VPI_CALLBACK`. None of these refusals reaches `cbPLIError`, which is
  registered after them.
- **cbPLIError.** `$act_pli` calls `vpi_get(vpiSize, NULL)`, which returns
  `vpiUndefined` (-1) with `LLG_VPI_HANDLE`. The record runs at the next
  routine call, after the failing one returned: before the report line, which
  calls `vpi_printf` after reading `vpi_chk_error`, and again before
  `returning` for the second failing call; inside it `vpi_chk_error` gives
  that error (level 3, state 3 = `vpiRun`, `LLG_VPI_HANDLE`). The routine
  itself calls `vpi_get(vpiSize, NULL)`, which is not reported again
  (decision A20-D20).
- **cbError.** L65047-L65048: "On a cbError callback, the routine
  vpi_chk_error() can be called to retrieve error information."; 20.9
  (L34909-L34913): "$fatal shall generate a run-time fatal error ... $error
  shall be a run-time error."; 16.3 (L21073): "assert statement fails
  and no else clause is specified, the tool shall, by default, call $error". At 1 ns the record runs
  for `$error("first error 0")` and for the failing `assert (x == 2)`
  without an action block, each with level 3, state 3 and
  `LLG_RUNTIME_ERROR` and the report in the message; `$warning`, `$info` and
  the assertion with an `else` action do not run it. The message is plain
  text (`plain`: no scope or hint separator byte of the runtime's message
  frame) and starts with the report's `file:line:col` (`at actions.sv:l:c`).
- **Removal.** `$act_remove` removes the three records (each 1); the next
  routine error and `$error("unobserved error")` run nothing.

## strengths (38.15, 38.36.1)

`$st_read` reads `vpiStrengthVal` of nets driven with strengths, of the
variable `a` and of the vector `v`; each bit prints `[i]logic s0 s1` (hex
Annex K codes: `80` supply, `40` strong, `20` pull, `08` weak, `01` HiZ).
The strengths follow 28.11 and 28.12; the `%v` of each net (We1 Pu0 St1 StX
Pu1 StL StH HiZ Su1 Pu1 We0 53X) gives the same levels.

- **Values.** 38.15 (L62675-L62677): "If the format field in the s_vpi_value
  structure is set to vpiStrengthVal, the value.strength pointer shall point
  to an array of s_vpi_strengthval structures. ... If the object is a reg or
  variable, the strength will always be returned as strong." A known value
  reports its strength in `s0` and `s1` (`w1` We1: `08 08`; `w9` supply1:
  `80 80`); `w8` (undriven) is z with `01 01`; the variable `a` is strong.
  An unknown value reports `x` with the strength of its 1 part in `s0` and of
  its 0 part in `s1` (L62608-L62611 only says "refer to strength coding in
  Annex K"; decision A20-D21): `w4` StX `40 40`, `w6` StL `01 40`, `w7` StH
  `40 01`, `w12` 53X `08 20`.
- **Strength-only changes.** 38.36.1 (L64771-L64772): "If a cbValueChange
  callback is registered and the format is set to vpiStrengthVal, then the
  callback shall occur whenever the object changes strength, including
  changes that do not result in a value change." `w` and `v[1]` have a strong
  and a weak driver of `d`. At 2 ns `en1 = 0` leaves We1 and at 3 ns
  `en1 = 1` St1 again: the strength records on `w`, `v` and `v[1]` run, the
  `vpiBinStrVal` record on `w` does not (no value change), and `v[0]` (one
  strong driver) does not change. At 4 ns `en2 = 0` leaves St1 (no change).
  At 5 ns `d = 0`: every record runs once (St0), the value record too. At
  6 ns `en1 = 0` makes `w` and `v[1]` z (`01 01`). The record removed right
  after its registration never runs. Records on the same storage run newest
  first (decision S43-D6). The records of `w` run before those of `v` at
  every step: the gates one write wakes are evaluated in the order of their
  declarations (decision T1-D15), and nets with several drivers are resolved
  in the order of their first driver write.

## string_puts (38.34)

`$sp_put` writes the string variables `s`, `t` and `u` with delays (the
`vpiSimTime` delays are 1 ns ticks under `` `timescale 1ns/1ns``); `$sp_cancel`
cancels the event it kept. 38.34 (L64176-L64183): "The routine can be applied
to nets, variables, variable selects, memory words, named events, system
function calls, sequential UDPs, and scheduled events. ... vpiInertialDelay
All scheduled events on the object shall be removed before this event is
scheduled. vpiTransportDelay All events on the object scheduled for times
later than this event shall be removed (modified transport delay)."

- `s3` (inertial, 3) is removed by `s4` (inertial, 4): `s` changes once, at
  5 ns, which wakes `always @(s)` (`5: s changed to s4`).
- `t2` and `t5` (transport) both happen: `t2` at 3 ns (the display at 3 ns
  runs after the earlier-scheduled write, decision S42-D5) and `t5` at 6 ns.
- `u6` with `vpiReturnEvent` returns a `vpiSchedEvent` handle (L64197-L64199:
  "If the flags argument also has the bit mask vpiReturnEvent,
  vpi_put_value() shall return a handle of type vpiSchedEvent to the newly
  scheduled event"); `vpiCancelEvent` at 2 ns removes it, so `u` stays `u0`.
- A delayed put without a time is `LLG_VPI_TIME`; `vpiForceFlag` on a string
  and a delayed put to the queue element `q[0]` are `LLG_VPI_FLAGS` with
  level 3 (decisions A20-D22, A19-D23).

## systf_evaluators (36.2, 9.4.2, 10.6.2)

`$plus1(v)` is a user system function whose calltf returns `v + 1`. A user
system function is called like any function (36.2), but its calltf may write
any object through VPI, so the waiting process evaluates each context itself
(the way it evaluates a context DPI import) instead of the read-only change
callback. The number of calltf calls is not observable here and is not
specified; the values are.

- `always @($plus1(a))` waits for a change of the call's value (9.4.2): the
  write `a = 5` at 2 ns wakes it once (`event=1`), and `a = 6` at 5 ns once
  more (`event=2` at 6 ns).
- `force y = $plus1(a)` at 1 ns follows its source (10.6.2): `y=1`, then
  `y=6` and `y=7` after the writes.
- `wait (twice(a) == 14)` calls `$plus1` through a function and completes at
  5 ns, when `a = 6`.
- `$monitor` with a `$plus1(a)` argument prints at 3 ns (its first Postponed
  region) and again when `a` changes at 5 ns.

## Decisions

The choices where the text is silent are the portable cases A20-D1 to A20-D4
in `tests/fixtures/sim/lrm_decisions/` (`docs/lrm_decisions.md`): file
descriptors given to the mcd routines (A20-D1), the names of the standard
streams (A20-D2, `stdout` for channel 1 and `0x80000001`, `stdin` and `stderr`
for `0x80000000` and `0x80000002`), the count and status of a write to several
or partly closed channels (A20-D3), and closing or flushing channels that are
not open (A20-D4). The value-array choices are A20-D5 (argument errors, get
flags, no partial writes), A20-D6 (x and z read as 0 in the raw two-state
form), A20-D7 (`vpiPropagateOff` notifies no fanout) and A20-D8 (no puts to net
arrays). The callback choices are A20-D9 (`cbForce`/`cbRelease` timing,
object matching and VPI forces; `cbAssign`/`cbDeassign` are refused) and A20-D10
(`cbDisable` timing, inactive and enclosing blocks); A20-D11 covers
`vpi_control(vpiReset)` and `vpiSetInteractiveScope`. The delay choices are A20-D12 (counts and order),
A20-D13 (`mtm_flag`, `append_flag`, `pulsere_flag`), A20-D14 (objects with
delays) and A20-D15 (`cbTchkViolation`); the delay objects of VPI-F8 are
A20-D16 (`vpiDelay` expressions), A20-D17 (module input port delays),
A20-D18 (intermodule paths) and A20-D19 (runtime-valued and read-only
delays). A20-D20 covers the action callbacks (`cbError` reports,
`cbPLIError` and `cbSignal` safe points) and A20-D21 the strength fields of
an unknown value; A20-D22 the delayed puts to strings and A20-D23 the
subarray handles (NULL with an error).
