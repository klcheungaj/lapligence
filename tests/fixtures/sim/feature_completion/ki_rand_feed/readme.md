# randfeed: every class randomize call site calls a feed function

A class `randomize()` call without inline constraints calls the feed
function of its problem: one generated method per class of the randomized
object and set of randomized variables, shared by every call site and every
instance of the body that holds the site. A call with inline constraints
(`randomize() with`) calls a feed of its own, lowered in the caller's scope:
it borrows the caller's automatic variables the block names by address and
reads them in place. Each call site keeps its own solver session and message
text, so its caches, warnings and random draws are those it had when the feed
was inline in the caller
([lowering contract](../../../../../src/sim/codegen/services.md#constrained-randomization)).
The unit tests in `src/sim/codegen/lowering/randomization/feed_tests.rs` count
the generated feed functions and check that every class site calls one; these
fixtures check the behaviour through the public CLI in both optimizer modes
and every value backend
([suite](../../../../sim_feature_completion/ki_rand_feed.rs)). Every `.out` but
`inline_real.out` is the standard output of an industry-standard simulator on
the same source. Line numbers refer to
`docs/specification/SystemVerilog-1800-2009.txt`.

## Many call sites of several classes

`many_sites.sv` randomizes objects of four classes from about thirty call
sites: an initial block, a module instantiated three times, the methods of a
sequence-like class, a base-class handle that holds a derived object, a
variable list (`randomize(b)`, `randomize(a, b)`), `null`, and calls after
`rand_mode` and `constraint_mode` changes. Each line prints a count of
results that break a constraint (`bad`, always 0), fully determined values or
hook counts, so it holds for every legal draw.

- 18.6.1 L30402-30403: "The randomize() method returns 1 if it successfully
  sets all the random variables and objects to valid values; otherwise, it
  returns 0." (`cfg list: ok=0`, `cfg null after change: ok=0`)
- 18.5.2 L29563-29565 and L29567-29568: "The randomize() method is virtual and
  therefore honors constraints of the object on which it was called,
  regardless of the data type of the object handle through which the method
  was called." "Any constraint in a derived class having the same name as a
  constraint in its superclass shall replace the inherited constraint of that
  name." (`lp` through `base_h`, `seq` through `h`: `len` in 9..12)
- 18.6.2 L30445-30447: "When obj.randomize() is invoked, it first invokes
  pre_randomize() on obj [...] After the new random values are computed and
  assigned, randomize() invokes post_randomize() on obj" (the `pre`/`post`
  counts: one each per call)
- 18.6.3 L30471-30473: "If randomize() fails, the constraints are infeasible,
  and the random variables retain their previous values." "If randomize()
  fails, post_randomize() is not called." (`cfg list: ok=0 a=5 b=20`)
- 18.8 L30647-30649: "When a random variable is inactive, it is treated the
  same as if it had not been declared rand or randc. Inactive variables are
  not randomized by the randomize() method" (`rand_mode: len=3`)
- 18.9 L30749-30750: "When a constraint is inactive, it is not considered by
  the randomize() method." (`constraint_mode: bad=0`: with `align_c` off and
  `limit` 2, `addr` is 0 or 1)
- 18.11 L30838-30840: "When randomize is called with arguments, those
  arguments designate the complete set of random variables within that
  object; all other variables in the object are considered state variables."
  (`cfg list`, `cfg both`)
- 18.11.1 L30886-30889: "The randomize method accepts the special argument
  null to indicate no random variables for the duration of the call. [...] A
  checker evaluates all constraints and simply returns 1 if all constraints
  are satisfied and 0 otherwise." (`cfg null`)

## A feed reached again through its hook

`recursive_hook.sv` chains five objects of one class; each object's
`post_randomize()` randomizes the next one, so the feed function of the class
calls itself through the hook. The chain is randomized from an initial block
and, from its middle, from a class method. Each line prints the hook counts
of one object and the number of results that break the constraint.

- 18.6.2 L30445-30447: "When obj.randomize() is invoked, it first invokes
  pre_randomize() on obj [...] After the new random values are computed and
  assigned, randomize() invokes post_randomize() on obj" (each object counts
  one `pre` and one `post` per randomization of the chain that reaches it:
  3, then 5 from the third object on)
- 18.6.1 L30402-30403: "The randomize() method returns 1 if it successfully
  sets all the random variables and objects to valid values; otherwise, it
  returns 0." (`fails=0 bad=0`)

## Inline constraints read every kind of caller variable

`inline_kinds.sv` randomizes with inline constraints that read the caller's
packed locals, by-value and `ref` formals, `this` properties, queues
(`inside`), dynamic, fixed and associative arrays (`size()`, an element,
`foreach`), an unpacked struct member and a string (`.len()`). The calls sit
in a process, a function, a task, a class method, a nested `foreach` (both
loop indices), joined and detached fork branches (a fork-local automatic and
the forking process's locals) and a function whose `ref` formal is bound to
its caller's `ref` formal. Every constraint has a single solution, so each
line is fully determined.

- 18.7 L30536-30537: "The randomize() with constraint block can also reference
  local variables and subroutine arguments, eliminating the need for mirroring
  a local state as member variables in the object class."
- 18.7 L30547-30549: "begins with the randomize() with object class; that is,
  the class of the object handle used in the method call to randomize. Then,
  if a name fails to resolve within the randomize() with object class, the
  name is resolved normally starting in the scope containing the inline
  constraint." (`this=63`: `member + mq.size()` of the calling method's
  object)
- 12.7.3 L18211-18212: "As in a for-loop (12.7.1), a foreach-loop creates an
  implicit begin-end block around the loop statement, containing declarations
  of the loop variables with automatic lifetime." (`foreach i=1 j=2 idx=12`)
- 9.3.2 L11480-11481: "Variables declared in the block_item_declaration of a
  fork-join block shall be initialized to their initialization value
  expression whenever execution enters their scope and before any processes
  are spawned." (`cap=40`, `cap=41`, `cap=50`, `cap=51`)
- 13.5.2 L19103-19104: "Arguments passed by reference are not copied into the
  subroutine area, rather, a reference to the original argument is passed to
  the subroutine. The subroutine can then access the argument data via the
  reference." (`nested ref rf=33`)

## Inline constraints in more caller contexts

`inline_contexts.sv` randomizes with inline constraints in a constructor
(`this.randomize() with`), a static class method, a joined fork branch of a
task that reads the task's `ref` and input formals, a joined fork branch of a
class method that reads the method's `ref` formal, a branch-local automatic
and the object's property, and a detached branch that reads a fork-local
automatic.

- 18.7 L30536-30537: "The randomize() with constraint block can also reference
  local variables and subroutine arguments, eliminating the need for mirroring
  a local state as member variables in the object class."
- 9.3.2 L11480-11481: "Variables declared in the block_item_declaration of a
  fork-join block shall be initialized to their initialization value
  expression whenever execution enters their scope and before any processes
  are spawned." (`join_none branch v=9`)
- 13.5.2 L19103-19104: "Arguments passed by reference are not copied into the
  subroutine area, rather, a reference to the original argument is passed to
  the subroutine. The subroutine can then access the argument data via the
  reference." (`task fork v=11`, `join branch v=14`)

## Inline constraints read borrowed values in place

`inline_values.sv` reads a record with a string member, a 40-element fixed
array, class handles (a local and an input formal) and a string formal. A
`ref` formal names a static property that `pre_randomize()` changes: the
constraint reads the value the variable has when the solver runs, after the
hook. A `post_randomize()` builds a chain of objects with an inline call, so
that call's feed is reached again through its own hook.

- 18.6.2 L30445-30447: "When obj.randomize() is invoked, it first invokes
  pre_randomize() on obj and also all of its random object members that are
  enabled. After the new random values are computed and assigned, randomize()
  invokes post_randomize() on obj" (`after pre_randomize: v=15 level=15`;
  `depth=3 v=23`)
- 13.5.2 L19103-19104: "Arguments passed by reference are not copied into the
  subroutine area, rather, a reference to the original argument is passed to
  the subroutine." (`v=15`: the hook's write is seen through `r`)

## Inline constraints read the caller's reals

`inline_real.sv` reads real locals, input and `ref` formals, a class
property, fixed, dynamic and queue real arrays, a fork-captured real and a
`foreach` index over a real array through `int'()` and `$rtoi()`, from a
process, a function, a task, a class method and a fork branch. The
industry-standard simulator does not implement real variables or system
function calls in constraint blocks, so `inline_real.out` is derived by hand:
each constraint has a single solution.

- 18.3 L29224-29225: "Constraints can be any SystemVerilog expression with
  variables and constants of integral type (e.g., bit, reg, logic, integer,
  enum, packed struct)." (each real is read through a cast to an integral
  value)
- 6.12.2 L5531-5533: "Real numbers shall be converted to integers by rounding
  the real number to the nearest integer, rather than by truncating it. [...]
  If the fractional part of the real number is exactly 0.5, it shall be
  rounded away from zero." (`int'(1.5)` is 2: `process ... d=2`, `function
  ... c=22`; `int'(6.6)` is 7: `fork a=7`)
- 18.7 L30536-30537: "The randomize() with constraint block can also reference
  local variables and subroutine arguments, eliminating the need for mirroring
  a local state as member variables in the object class."
