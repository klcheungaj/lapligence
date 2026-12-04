//! simb-scopes: value scopes only where an owner can register. Frame cells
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
/// local of those types keeps its frame cell without a scope node; a wider
/// cell keeps its node, and so does every cell of a model with the VPI
/// catalog, whose automatics an application can reach.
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
        plain.matches("llg_value_scope_register(").count(),
        1,
        "{plain}"
    );
    assert_eq!(
        plain.matches("llg_value_scope_register_object(").count(),
        0,
        "{plain}"
    );
    // The copy of input `n`, `narrow`, `word` and `wide`.
    assert_eq!(plain.matches("= (sv4_t){0};").count(), 4, "{plain}");
    assert_eq!(plain.matches("= (double){0};").count(), 1, "{plain}");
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
