# simb-defects-6: differences from an industry-standard simulator

Reduced cases, one group per item. Every `.out` file is the output of an
industry-standard simulator on the same source; the negative cases are
rejected there too unless their section says otherwise. The sources run
through the public CLI in both optimizer modes
([suite](../../../../sim_feature_completion/ki_simb_defects_6.rs)). Line
numbers refer to `docs/specification/SystemVerilog-1800-2009.txt`.

## 1. `foreach` over an element of a nested container

`foreach (aq[5][i])` over `logic [7:0] aq[int][$]` walked the keys of `aq`
instead of the elements of `aq[5]`: the loop took the variable the frontend
resolves the array to and ignored the select. The same happened for every
element selected by integral indices (fixed, queue and dynamic levels, and
selects that cross an associative level such as `aaq[1][4]`). The loop now
iterates the element the select names: queue and dynamic levels count to the
element's size at every test, an associative level walks the keys of the
nested array, a missing outer key gives no iteration and creates nothing.
`foreach_nested_elements.sv` covers associative, queue, dynamic and fixed
outer levels, multidimensional fixed views, record and fixed-element members,
string keys, class properties, `ref` formals, automatic locals, packed
element bits, 65-bit elements and string elements.

The 2009 text names only an identifier as the loop's array; the element
select form is an extension (the frontend warns `-Wnonstandard-foreach`)
that llg and the other simulator accept with the same meaning. Changing the
array's size inside the loop is undefined, so the cases do not.

Two forms stop with a located error: a fixed level holding containers
(`foreach (af[3][j, i])` over `int af[int][2][$]`,
`foreach_element_fixed_level.sv`; the other simulator iterates it, and a
run-time index below a fixed element is a known llg limit), and a selection
that calls a function (`foreach (aq[next()][i])`,
`foreach_element_call_index.sv`), which every bound test would call again.

- 12.7.3 L18183-18184: "The foreach-loop construct specifies iteration over
  the elements of an array. Its argument is an identifier that designates any
  type of array followed by a comma-separated list of loop variables enclosed
  in square brackets."
- 12.7.3 L18231-18232: "If the dimensions of a dynamically sized array are
  changed while iterating over a foreach-loop construct, the results are
  undefined and may cause invalid index values to be generated."
