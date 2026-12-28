//! Value scopes only where an owner can register. Frame cells
//! that own nothing register no scope node; the fixtures run every exit path
//! of the cells and owners around them. Every `.out` is the output of an
//! industry-standard simulator on the same source; the fixture readme says
//! what each source exercises.
use super::sim_cli;
use llg::core::compile::{compile_sources_checked, CompileOpts, OwnedSource};
use llg::core::db::Db;
use llg::sim::codegen::{generate_from_db_with_codegen_options, CodegenOptions};

const SUITE: &str = "feature_completion/ki_simb_scopes";

/// The model C of in-memory `source` (top `tb`), with or without the VPI
/// catalog.
fn render(name: &str, source: &str, vpi: bool) -> String {
    let compiled = compile_sources_checked(
        &[OwnedSource::compilation_unit(name, source)],
        &CompileOpts {
            top: Some("tb".to_owned()),
            ..Default::default()
        },
    )
    .expect("valid in-memory scope fixture");
    let database = Db::from_slang(&compiled.snapshot).expect("owned database");
    generate_from_db_with_codegen_options(
        &database,
        &CodegenOptions {
            vpi,
            ..Default::default()
        },
    )
    .expect("scope fixture emits C")
    .model_c
}

/// Packed cells of at most 64 bits and real cells own nothing, so a proven
/// local of those types keeps a frame cell without a scope node: in a
/// coroutine a pooled frame field of its block (`Frame::plain_frame_cell`),
/// which needs no zeroing; a wider cell keeps its zeroed cell, registered
/// outside the address index (`llg_value_scope_register_cells`), and every
/// cell of a model with the VPI catalog, whose automatics an application can
/// reach, keeps an indexed node.
#[test]
fn cells_that_own_nothing_register_no_node() {
    let source = r#"
module tb;
    task automatic work(input int n);
        int narrow;
        real fraction;
        logic [63:0] word;
        logic [64:0] wide;
        narrow = n;
        fraction = 0.5;
        word = 64'(n);
        wide = 65'(n) << 64;
        #1;
        $display("%0d %0.1f %0h %0h", narrow, fraction, word, wide);
    endtask
    initial work(3);
endmodule
"#;
    let plain = render("cells.sv", source, false);
    assert_eq!(
        plain.matches("llg_value_scope_register_cells(").count(),
        1,
        "{plain}"
    );
    assert_eq!(
        plain.matches("llg_value_scope_register(").count(),
        0,
        "{plain}"
    );
    assert_eq!(
        plain.matches("llg_value_scope_register_object(").count(),
        0,
        "{plain}"
    );
    // `wide`; the copy of input `n`, `narrow` and `word` are pooled frame
    // fields (the `#1` lies in their block), `fraction` a real one.
    assert_eq!(plain.matches(", 0, sizeof(sv4_t));").count(), 1, "{plain}");
    assert_eq!(plain.matches("    sv4_t _llg_qv_").count(), 3, "{plain}");
    assert_eq!(plain.matches("    double _llg_qd_").count(), 1, "{plain}");
    assert_eq!(plain.matches("F->_llg_qd_0 = 0.0;").count(), 1, "{plain}");
    assert!(!plain.contains("= (double){0};"), "{plain}");
    let catalog = render("cells.sv", source, true);
    assert_eq!(
        catalog.matches("llg_value_scope_register(").count(),
        4,
        "{catalog}"
    );
    assert_eq!(
        catalog.matches("llg_value_scope_register_object(").count(),
        1,
        "{catalog}"
    );
}

#[test]
fn cells_across_exits_suspension_kill_and_finish() {
    let expected = include_str!("../fixtures/sim/feature_completion/ki_simb_scopes/cell_exits.out");
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "cell_exits",
            expected,
            "INFO: cell_exits.sv:87:7: [SIM-001] (tb @ 25 ns) $finish called\n",
            &[],
            args,
        );
    }
}

/// The marks `c` declares for value-scope regions (lexical blocks and calls),
/// each with the number of `llg_value_scopes_end_since` calls on it. Frame
/// base marks are not regions.
fn region_marks(c: &str) -> Vec<(String, usize)> {
    let identifier = |text: &str| {
        let start = text
            .rfind(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
            .map_or(0, |at| at + 1);
        text[start..].to_owned()
    };
    let lines: Vec<&str> = c.lines().collect();
    // A C-stack frame's region marks are pooled (`_llg_pvs_`): sibling
    // regions take the same variable, so a region's ends are those before
    // the next region that takes its variable.
    let marks: Vec<(usize, String)> = lines
        .iter()
        .enumerate()
        .filter_map(|(at, line)| {
            let (left, _) = line.split_once(" = llg_value_scope_mark()")?;
            Some((at, identifier(left)))
        })
        .filter(|(_, name)| {
            ["_llg_mark_", "_llg_call_mark_", "_llg_pvs_"]
                .iter()
                .any(|prefix| name.starts_with(prefix))
        })
        .collect();
    marks
        .iter()
        .map(|(at, name)| {
            let next = marks
                .iter()
                .find(|(other, again)| other > at && again == name)
                .map_or(lines.len(), |(other, _)| *other);
            let end = format!("{name});");
            let ends = lines[*at..next]
                .iter()
                .filter(|line| line.contains("llg_value_scopes_end_since(") && line.ends_with(&end))
                .count();
            (name.clone(), ends)
        })
        .collect()
}

/// Narrow RTL and loops whose regions register nothing take no marks: each
/// frame keeps only its base mark.
#[test]
fn regions_without_owners_take_no_marks() {
    let source = r#"
module tb;
    logic [7:0] a, b, y;
    function automatic logic [7:0] mix(input logic [7:0] p, input logic [7:0] q);
        logic [7:0] t;
        t = p ^ q;
        for (int i = 0; i < 8; i++) begin
            logic [7:0] s;
            s = t << i;
            if (s == 0) break;
            if (s[0]) continue;
            t = t + s;
        end
        return t;
    endfunction
    always_comb begin
        logic [7:0] u;
        u = mix(a, b);
        y = u + 1;
    end
    initial begin
        a = 3;
        b = 5;
        #1 $display("%0d", y);
    end
endmodule
"#;
    let c = render("narrow_regions.sv", source, false);
    assert!(region_marks(&c).is_empty(), "{c}");
    assert_eq!(
        c.matches("llg_value_scope_mark()").count(),
        c.matches("_llg_frame_base = llg_value_scope_mark()")
            .count(),
        "{c}"
    );
    // With the VPI catalog the narrow cells keep their nodes, so the blocks
    // that declare them register owners and take marks.
    let c = render("narrow_regions.sv", source, true);
    assert!(!region_marks(&c).is_empty(), "{c}");
}

/// Only the block that declares a string and the `$display` that clones it
/// take marks (the narrow locals are proven frame cells that own nothing).
/// The first `break` leaves the string's block and the loop body: it ends the
/// scopes since the block's mark. The second leaves only the loop body, which
/// owns nothing: it ends nothing.
#[test]
fn owner_regions_take_marks_and_jumps_end_the_outermost_owner() {
    let source = r#"
module tb;
    function automatic int scan(input int n);
        int hits;
        hits = 0;
        for (int i = 0; i < n; i++) begin : body
            int k;
            k = i * 2;
            begin : inner
                string s;
                s = "x";
                if (k > 4) break;
                hits += k;
                $display("%s", s);
            end
            if (k == 6) break;
        end
        return hits;
    endfunction
    initial $display("%0d", scan(9));
endmodule
"#;
    let c = render("owner_regions.sv", source, false);
    let marks = region_marks(&c);
    assert_eq!(marks.len(), 2, "{marks:?}\n{c}");
    // The string's block, at its close and the first `break`; the display's.
    assert_eq!(marks[0].1, 2, "{marks:?}\n{c}");
    assert_eq!(marks[1].1, 1, "{marks:?}\n{c}");
    let block = c
        .find(&format!("{} = llg_value_scope_mark()", marks[0].0))
        .unwrap();
    assert!(
        c[block..].find("llg_value_scope_register_object(").unwrap() < 200,
        "{c}"
    );
}

/// A call takes a mark only when its arguments register owners: the string
/// argument's, not the packed one's.
#[test]
fn call_regions_mark_only_owner_arguments() {
    let source = r#"
module tb;
    function automatic int len_of(input string s);
        return s.len();
    endfunction
    function automatic int twice(input int v);
        return 2 * v;
    endfunction
    initial begin
        int a;
        a = twice(3);
        a += len_of({"ab", "c"});
        $display("%0d", a);
    end
endmodule
"#;
    let c = render("call_regions.sv", source, false);
    let calls: Vec<_> = region_marks(&c)
        .into_iter()
        .filter(|(name, _)| name.starts_with("_llg_call_mark_"))
        .collect();
    assert_eq!(calls.len(), 1, "{calls:?}\n{c}");
    assert_eq!(calls[0].1, 1, "{calls:?}\n{c}");
    let call = c
        .find(&format!("{} = llg_value_scope_mark()", calls[0].0))
        .unwrap();
    assert!(
        c[call..].find("fn_tb_len_of(").unwrap()
            < c[call..].find("llg_value_scopes_end_since(").unwrap()
    );
    assert!(!c[call..].contains("fn_tb_twice(&"), "{c}");
}

#[test]
fn owners_across_exits_suspension_calls_and_kill() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_scopes/region_exits.out");
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "region_exits",
            expected,
            "INFO: region_exits.sv:142:7: [SIM-001] (tb @ 16 ns) $finish called\n",
            &[],
            args,
        );
    }
}

/// Wide temporaries live in scopes outside the address index; their payloads
/// are released on early returns, loop exits, suspension, a killed wait,
/// recursion, assertion and NBA evaluation and $finish.
#[test]
fn temporaries_across_exits_suspension_assertions_and_finish() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_scopes/temporaries.out");
    for args in [&[][..], &["--no-opt"][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "temporaries",
            expected,
            "INFO: temporaries.sv:97:5: [SIM-001] (tb @ 27 ns) $finish called\n",
            &[],
            args,
        );
    }
}
