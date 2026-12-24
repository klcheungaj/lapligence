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
fn inline_constraints_have_feeds_of_their_own() {
    // An inline block is part of its call's problem, so each inline call
    // has its own feed, lowered in the caller's scope; the plain call shares
    // the class's feed.
    let model = lowered(&format!(
        "{CLASSES} module tb; wide h = new; int k = 3; initial begin \
         void'(h.randomize() with {{ x == k; }}); void'(h.randomize() with {{ x == k; }}); \
         void'(h.randomize()); end endmodule"
    ));
    assert_eq!(counts(&model), (3, 3, 3));
    let inline = model
        .funcs
        .iter()
        .filter(|function| function.caller_frame.is_some())
        .count();
    assert_eq!(inline, 2);
}

/// How many problems `source` feeds in place: such a feed begins with its
/// site's own session, a feed function with its caller's site record.
fn in_place_feeds(source: &str) -> usize {
    source.matches("llg_cr_begin(llg_rand_session_").count()
}

#[test]
fn every_class_randomize_site_calls_a_feed() {
    // Class randomize calls in every caller context, with and without inline
    // constraints, all call a feed; only `std::randomize`, whose variables
    // are the caller's own storage, is fed in place.
    let source = generated_c(&format!(
        "{METHOD_CLASSES} class owner; item h = new; int m = 2; \
         function int go(int a); return h.randomize() with {{ x == a + m; }}; endfunction \
         endclass \
         module tb; item h = new; wide w = new; owner o = new; int n; bit [3:0] v; \
         function automatic int f(ref int r); return w.randomize() with {{ z == r; }}; endfunction \
         task automatic t(int b); int q[$] = '{{b}}; #1; void'(h.randomize() with {{ x inside {{q}}; }}); endtask \
         initial begin automatic int k = 1; automatic int q[$] = '{{1, 2}}; \
           void'(h.randomize()); void'(w.randomize(x)); void'(h.randomize(null)); \
           void'(w.again()); void'(h.randomize() with {{ x == k; }}); n = f(k); n = o.go(k); \
           t(k); foreach (q[i]) void'(w.randomize() with {{ y == i; }}); \
           fork void'(h.randomize() with {{ x < k; }}); join \
           void'(std::randomize(v) with {{ v < k; }}); end endmodule"
    ));
    assert_eq!(in_place_feeds(&source), 1, "{source}");
    let feeds = source
        .matches("llg_cr_begin(llg_rand_feed_session(_llg_site))")
        .count();
    let functions = source
        .lines()
        .filter(|line| line.starts_with("static void llg_rand_feed_") && line.ends_with(") {"))
        .count();
    assert!(functions >= 10, "{source}");
    assert_eq!(feeds, functions, "{source}");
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
    let signature = "void llg_rand_feed_0(void * _this, sv4_t* _llg_status, uint32_t _llg_site, sv4_t* _llg_t, int32_t depth";
    assert!(
        source.contains(&format!("static LLG_MAYBE_UNUSED {signature});")),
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
            .matches("llg_value_scope_begin_temporaries(llg_rand_feed_cover(")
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
fn module_instances_share_one_inline_feed_body() {
    // Each instance copy of an inline-constraint call site has a feed and a
    // problem of its own (the block reads the instance's statics), but the
    // feed bodies, and the bodies of the task holding the call, differ only
    // in instance operands: the statics, the feed, its temporary count and
    // the site record, whose problem is the instance's. One body serves
    // every copy, so a copy costs a thunk, a record and its problem tables.
    let model = |instances: usize| {
        let units = (0..instances)
            .map(|index| format!("m u{index}(); "))
            .collect::<String>();
        generated_c(&format!(
            "{CLASSES} module m; int lim = 9; int bad; \
             task automatic run(int lo); item h = new; \
             if (!h.randomize() with {{ y < lim; x >= lo; }}) bad++; endtask \
             initial run(1); endmodule module tb; {units}endmodule"
        ))
    };
    let small = model(5);
    let large = model(50);
    for (source, instances) in [(&small, 5), (&large, 50)] {
        // Every feed (one per dynamic class case, `item` and `wide`) and
        // every copy of the calling task is a thunk into a shared body.
        let lines = source.lines().collect::<Vec<_>>();
        let thunks = |prefix: &str| {
            lines
                .windows(2)
                .filter(|pair| pair[0].starts_with(prefix) && pair[0].ends_with(") {"))
                .map(|pair| pair[1].trim_start().starts_with("llg_shared_body_"))
                .collect::<Vec<_>>()
        };
        let feeds = thunks("static void llg_rand_feed_");
        assert_eq!(feeds.len(), 2 * instances, "{source}");
        assert!(feeds.iter().all(|shared| *shared), "{source}");
        let tasks = thunks("static void fn_cI_tbZpu");
        assert_eq!(tasks.len(), instances, "{source}");
        assert!(tasks.iter().all(|shared| *shared), "{source}");
    }
    // Bounded growth per copy; an unshared feed and task cost about 300
    // lines each.
    let per_instance = (large.lines().count() - small.lines().count()) / 45;
    assert!(per_instance < 120, "{per_instance} lines per instance");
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
        .find(|line| line.contains("llg_value_scope_begin_temporaries(llg_rand_feed_cover("))
        .expect("a lending frame");
    assert_eq!(
        prologue.matches("llg_rand_feed_cover(").count(),
        40,
        "{prologue}"
    );
}

#[test]
fn an_inline_feed_borrows_the_callers_storage_by_address() {
    // The feed reads the caller's variables in place (18.7): the call passes
    // the address of each automatic it names, a `ref` formal's descriptor
    // and the object's handle cell; static storage needs no capture.
    let source = format!(
        "{CLASSES} module tb; wide w = new; int g = 4; \
         function automatic int f(ref int r, input int a); int l = 1; string s = \"ab\"; \
         return w.randomize() with {{ z == r + a + l + s.len() + g; }}; endfunction \
         initial begin automatic int k = 1; void'(f(k, 2)); end endmodule"
    );
    let model = lowered(&source);
    let feed = model
        .funcs
        .iter()
        .find(|function| function.caller_frame.is_some())
        .expect("an inline feed");
    let frame = feed.caller_frame.as_ref().unwrap();
    let kinds = frame
        .captures()
        .iter()
        .map(|capture| {
            assert_eq!(
                capture.storage().ownership(),
                crate::sim::ir::StorageOwnership::Borrowed
            );
            (capture.storage().kind(), capture.initial().kind().clone())
        })
        .collect::<Vec<_>>();
    use crate::sim::ir::StorageKind::{Opaque, Packed, String};
    assert!(
        matches!(kinds.as_slice(), [(Opaque, IrExprKind::LocalRead(_)), rest @ ..]
            if rest.iter().any(|(kind, read)| *kind == Opaque && matches!(read, IrExprKind::FormalRead(0)))
                && rest.iter().any(|(kind, read)| *kind == Packed && matches!(read, IrExprKind::LocalRead(name) if name == "a1"))
                && rest.iter().any(|(kind, _)| *kind == String)
                && rest.iter().filter(|(kind, _)| *kind == Packed).count() == 2),
        "{kinds:?}"
    );
    let c = generated_c(&source);
    assert!(c.contains("(void*)(uintptr_t)r0"), "{c}");
}

#[test]
fn the_validator_rejects_a_caller_frame_that_does_not_borrow() {
    // A caller-frame capture must borrow the caller's automatic storage in
    // its own slot; an owned copy or a by-value formal is no borrow.
    let source = format!(
        "{CLASSES} module tb; wide w = new; \
         function automatic int f(ref int r, input int a); \
         return w.randomize() with {{ z == r + a; }}; endfunction \
         initial begin automatic int k = 1; void'(f(k, 2)); end endmodule"
    );
    let model = lowered(&source);
    model.validate().expect("the lowered model is valid");
    let feed = model
        .funcs
        .iter()
        .position(|function| function.caller_frame.is_some())
        .expect("an inline feed");
    let frame = model.funcs[feed].caller_frame.clone().unwrap();
    let mutated = |change: &dyn Fn(&mut Vec<IrCapture>)| {
        let mut captures = frame.captures().to_vec();
        change(&mut captures);
        let mut copy = model.clone();
        copy.funcs[feed].caller_frame = Some(crate::sim::ir::IrCallerFrame::new(
            frame.formals(),
            captures,
        ));
        copy.validate()
    };
    assert!(mutated(&|_| {}).is_ok());
    let owned = |captures: &mut Vec<IrCapture>| {
        let first = &captures[0];
        let storage = crate::sim::ir::StorageRef::new(
            first.storage().frame(),
            0,
            crate::sim::ir::StorageLifetime::Automatic,
            crate::sim::ir::StorageOwnership::Owned,
        )
        .with_kind(first.storage().kind());
        captures[0] = IrCapture::new(storage, first.initial().clone());
    };
    assert!(mutated(&owned).is_err());
    // The input formal `a` (index 1) is the activation's own copy, `a1`; a
    // capture may not name it as the caller's address formal.
    let by_value_formal = |captures: &mut Vec<IrCapture>| {
        let last = captures.last().unwrap().storage();
        captures.push(IrCapture::new(
            crate::sim::ir::StorageRef::new(
                last.frame(),
                captures.len() as u32,
                crate::sim::ir::StorageLifetime::Automatic,
                crate::sim::ir::StorageOwnership::Borrowed,
            )
            .with_kind(crate::sim::ir::StorageKind::Opaque),
            IrExpr::new(IrExprKind::FormalRead(1), 0, false, None),
        ));
    };
    assert!(mutated(&by_value_formal).is_err());
    let swapped_slots = |captures: &mut Vec<IrCapture>| captures.swap(0, 1);
    assert!(mutated(&swapped_slots).is_err());
}
