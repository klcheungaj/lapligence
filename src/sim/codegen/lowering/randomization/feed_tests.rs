//! Randomize call sites share the feed function of their problem: the
//! generated function count follows the classes and the variables the calls
//! randomize, never the number of call sites.
use super::*;
use crate::core::compile::{compile_sources_checked, CompileOpts, OwnedSource};

/// The IR of `source` (top `tb`).
fn lowered(source: &str) -> IrModel {
    let output = compile_sources_checked(
        &[OwnedSource::compilation_unit("feeds.sv", source.to_owned())],
        &CompileOpts {
            top: Some("tb".to_owned()),
            ..Default::default()
        },
    )
    .unwrap_or_else(|error| panic!("{source}: {error:?}"));
    let db = Db::from_slang(&output.snapshot).unwrap();
    lower_model(&db, &CodegenOptions::default())
        .unwrap_or_else(|error| panic!("{source}: {error}"))
        .model
}

/// (feed functions, problems, sites) of a model.
fn counts(model: &IrModel) -> (usize, usize, usize) {
    let feeds = model
        .funcs
        .iter()
        .filter(|function| function.rand_feed.is_some())
        .count();
    (feeds, model.rand_problems.len(), model.rand_sites.len())
}

const CLASSES: &str = "class item; rand bit [3:0] x; rand bit [3:0] y; \
     constraint c { x < y; } endclass \
     class wide extends item; rand bit [3:0] z; constraint d { z == x; } endclass ";

/// [`CLASSES`] with a method that randomizes its own object.
const METHOD_CLASSES: &str = "class item; rand bit [3:0] x; rand bit [3:0] y; \
     constraint c { x < y; } \
     function int again(); return randomize(); endfunction endclass \
     class wide extends item; rand bit [3:0] z; constraint d { z == x; } endclass ";

#[test]
fn call_sites_of_one_class_share_one_feed() {
    for sites in [1, 2, 9] {
        let calls = "void'(h.randomize()); ".repeat(sites);
        let model = lowered(&format!(
            "{CLASSES} module tb; wide h = new; initial begin {calls} end endmodule"
        ));
        assert_eq!(counts(&model), (1, 1, sites), "{sites} call sites");
    }
}

#[test]
fn a_feed_follows_the_dynamic_class_and_the_selection() {
    // A base handle dispatches over both classes; the derived handle, the
    // method and an other instance reuse those feeds. A variable list and
    // `null` randomize other variables, so they have feeds of their own.
    let model = lowered(&format!(
        "{METHOD_CLASSES} module m; wide w = new; initial void'(w.randomize()); endmodule \
         module tb; item h = new; wide w = new; m u0(); m u1(); m u2(); \
         initial begin void'(h.randomize()); void'(w.randomize()); \
         void'(w.again()); void'(h.randomize(x)); void'(h.randomize(null)); end endmodule"
    ));
    // Feeds: (item, wide) x (default, list, null) = 6. Sites: h.randomize()
    // is 2 (one per class), w.randomize() 1, the method 2 (its receiver can
    // be either class), the instances 3, the list and null forms 2 each.
    assert_eq!(counts(&model), (6, 6, 12));
}

#[test]
fn inline_constraints_keep_their_own_problem() {
    let model = lowered(&format!(
        "{CLASSES} module tb; wide h = new; int k = 3; initial begin \
         void'(h.randomize() with {{ x == k; }}); void'(h.randomize() with {{ x == k; }}); \
         void'(h.randomize()); end endmodule"
    ));
    assert_eq!(counts(&model), (1, 3, 1));
}

#[test]
fn a_variable_list_shares_its_feed_in_any_order() {
    let model = lowered(&format!(
        "{CLASSES} module tb; item h = new; initial begin \
         void'(h.randomize(x, y)); void'(h.randomize(y, x)); void'(h.randomize(y)); end endmodule"
    ));
    // Each call dispatches over `item` and `wide`: two feeds for `x, y` in
    // either order, two for `y`.
    assert_eq!(counts(&model), (4, 4, 6));
}
