# randfeed: randomize call sites share one feed function per problem

A class `randomize()` call without inline constraints calls the feed
function of its problem: one generated method per class of the randomized
object and set of randomized variables, shared by every call site and every
instance of the body that holds the site. Each call site keeps its own solver
session and message text, so its caches, warnings and random draws are those
it had when the feed was inline in the caller
([lowering contract](../../../../../src/sim/codegen/services.md#constrained-randomization)).
The unit tests in `src/sim/codegen/lowering/randomization/feed_tests.rs` count
the generated feed functions; these fixtures check the behaviour through the
public CLI in both optimizer modes and every value backend
([suite](../../../../sim_feature_completion/ki_rand_feed.rs)). Every `.out` is
the standard output of an industry-standard simulator on the same source.
Line numbers refer to `docs/specification/SystemVerilog-1800-2009.txt`.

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
