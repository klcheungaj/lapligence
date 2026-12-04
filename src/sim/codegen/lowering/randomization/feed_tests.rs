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

/// The generated C of `source` (top `tb`), unoptimized.
fn generated_c(source: &str) -> String {
    let execution = crate::sim::execution::ExecutionModel::lower(lowered(source))
        .unwrap_or_else(|error| panic!("{source}: {error}"));
    crate::sim::emit_c::render(&execution).unwrap_or_else(|error| panic!("{source}: {error}"))
}

/// The body of C function `name` in `source`.
fn c_function<'s>(source: &'s str, name: &str) -> &'s str {
    let start = source
        .find(&format!("{name}) {{\n"))
        .unwrap_or_else(|| panic!("no definition of `{name}`"));
    let end = source[start..].find("\n}\n").expect("function end") + start;
    &source[start..end]
}

#[test]
fn a_plain_feed_runs_on_its_callers_temporaries() {
    // A feed called per randomize must cost no more than the inline feed it
    // replaced: it begins no temporary scope and checks no receiver, takes
    // the site as an integer and writes the status through the caller's
    // address. Each caller lends it a run of its own temporaries.
    let source = generated_c(&format!(
        "{CLASSES} class user; wide h = new; \
         function int twice(); return h.randomize() + h.randomize(); endfunction endclass \
         module tb; wide w = new; user u = new; int n; \
         initial begin void'(w.randomize()); n = u.twice(); end endmodule"
    ));
    let signature =
        "void llg_rand_feed_0(void * _this, sv4_t* o1, uint32_t a0, sv4_t* _llg_t, int depth";
    assert!(
        source.contains(&format!("static {signature});")),
        "{source}"
    );
    let body = c_function(&source, signature);
    assert!(!body.contains("_llg_temp_scope"), "{body}");
    assert!(!body.contains("llg_class_require(_this"), "{body}");
    // The inline feed took one scope mark, its block's: the feed's body
    // block takes it now, so neither the feed's frame nor the call site
    // marks another.
    assert!(!body.contains("_llg_frame_base"), "{body}");
    let temps = source
        .split("enum { llg_rand_feed_0_temps = ")
        .nth(1)
        .and_then(|rest| rest.split(' ').next())
        .and_then(|count| count.parse::<usize>().ok())
        .expect("temporaries constant");
    assert!(temps > 0, "{source}");
    // The process and the method each lend a run and cover it.
    let calls = source
        .lines()
        .filter(|line| line.contains("llg_rand_feed_0(_llg_"))
        .collect::<Vec<_>>();
    assert_eq!(calls.len(), 3, "{source}");
    for call in calls {
        assert!(call.contains("u, &_llg_t["), "{call}");
    }
    let lines = source.lines().collect::<Vec<_>>();
    for (index, line) in lines.iter().enumerate() {
        if !line.contains("llg_rand_feed_0(_llg_") {
            continue;
        }
        // Above the call only its receiver is read (and the VPI call
        // origin reset), outside any new block.
        let above = lines[..index]
            .iter()
            .rev()
            .find(|line| {
                let line = line.trim_start();
                !line.starts_with("void* _llg_scalar_") && !line.starts_with("llg_vpi_next_origin")
            })
            .expect("a line above the call");
        assert!(
            !above.contains("llg_value_scope_mark()"),
            "{above}\n{line}\n{source}"
        );
    }
    assert_eq!(
        source
            .matches("llg_value_scope_begin(llg_rand_feed_cover(")
            .count(),
        2,
        "{source}"
    );
}

#[test]
fn a_recursive_feed_keeps_its_own_temporaries() {
    // The hook randomizes another object of the class, so the feed is
    // recursive and runs as a coroutine with its own temporaries; callers
    // outside the recursion still pass a run, of no slots.
    let source = generated_c(
        "class node; rand bit [3:0] v; node next; \
         function void post_randomize(); if (next != null) void'(next.randomize()); endfunction \
         endclass module tb; node a = new; initial begin a.next = new; void'(a.randomize()); end \
         endmodule",
    );
    assert!(
        source.contains("enum { llg_rand_feed_0_temps = 0 };"),
        "{source}"
    );
    assert!(
        source.contains("static llg_co_status_t llg_rand_feed_0_co("),
        "{source}"
    );
}

#[test]
fn module_instances_share_the_body_that_calls_a_feed() {
    // The site index is each instance's own call identity, so the instance
    // bodies that differ only in it share one body with the index as an
    // instance operand (`model/sharing.rs`).
    let source = generated_c(&format!(
        "{CLASSES} module m; item h = new; int ok; initial ok = h.randomize(); endmodule \
         module tb; m u0(); m u1(); m u2(); m u3(); m u4(); endmodule"
    ));
    let calls = source
        .lines()
        .filter(|line| line.contains("llg_rand_feed_0(_llg_"))
        .collect::<Vec<_>>();
    assert_eq!(calls.len(), 1, "{source}");
    assert!(calls[0].contains(", I->"), "{}", calls[0]);
}

#[test]
fn a_frame_calling_many_feeds_sizes_its_temporaries_linearly() {
    // One process randomizes objects of many classes: its temporary scope
    // covers the run of every feed with one helper call each, so the
    // expression grows with the number of feeds, not exponentially.
    let classes = (0..40)
        .map(|k| format!("class c{k}; rand bit [3:0] v; constraint k {{ v != {k}; }} endclass "))
        .collect::<String>();
    let calls = (0..40)
        .map(|k| format!("begin c{k} h = new; void'(h.randomize()); end "))
        .collect::<String>();
    let source = generated_c(&format!(
        "{classes} module tb; initial begin {calls} end endmodule"
    ));
    let prologue = source
        .lines()
        .find(|line| line.contains("llg_value_scope_begin(llg_rand_feed_cover("))
        .expect("a lending frame");
    assert_eq!(
        prologue.matches("llg_rand_feed_cover(").count(),
        40,
        "{prologue}"
    );
}
