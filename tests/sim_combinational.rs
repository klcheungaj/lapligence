//! Combinational members (decision T1-D15): processes that only compute
//! stores from what they are sensitive to run before the Active queue, in
//! dependency order. The fixtures and their expected values:
//! `tests/fixtures/sim/combinational/readme.md`.
use llg::core::compile::{compile_checked, CompileOpts};
use llg::core::db::Db;
use llg::sim::{codegen::generate_from_db_with_opts, opt::OptConfig};

use crate::sim_cli;

const SUITE: &str = "combinational";

fn render(stem: &str, options: &OptConfig) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sim/combinational")
        .join(format!("{stem}.sv"));
    let compiled = compile_checked(&CompileOpts {
        files: vec![path.to_string_lossy().into_owned()],
        top: Some("tb".to_owned()),
        ..Default::default()
    })
    .expect("combinational fixture compiles");
    let db = Db::from_slang(&compiled.snapshot).expect("owned combinational database");
    generate_from_db_with_opts(&db, options)
        .expect("combinational emit")
        .model_c
}

/// The entries of the model's rank table, in spawn order.
fn rank_table(source: &str) -> Vec<u32> {
    let start = source
        .find("llg_comb_rank_table[")
        .expect("the model has a combinational rank table");
    let body = &source[start..];
    let open = body.find('{').expect("rank table initializer");
    let close = body.find("};").expect("rank table end");
    body[open + 1..close]
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(|entry| entry.parse().expect("a rank"))
        .collect()
}

/// The ranks of the members of `stem`, ascending, which must be `1..=n`
/// and the same with and without optimization.
fn member_ranks(stem: &str) -> Vec<u32> {
    let optimized = rank_table(&render(stem, &OptConfig::default()));
    let plain = rank_table(&render(stem, &OptConfig::none()));
    assert_eq!(
        optimized, plain,
        "{stem}: ranks differ between optimizer modes"
    );
    let mut ranks = optimized
        .into_iter()
        .filter(|rank| *rank != 0)
        .collect::<Vec<_>>();
    ranks.sort_unstable();
    assert_eq!(
        ranks,
        (1..=ranks.len() as u32).collect::<Vec<_>>(),
        "{stem}: every rank once"
    );
    ranks
}

#[test]
fn logic_across_shared_instances_settles_once_per_input_change() {
    sim_cli::run_case(
        SUITE,
        "chain",
        include_str!("fixtures/sim/combinational/chain.out"),
        "INFO: chain.sv:46:5: [SIM-001] (tb @ 50 ns) $finish called\n",
        &[],
    );
    // Five stages of three processes each, the net `r`, and the links of the
    // four input ports whose actual is a net (a variable input formal shares
    // storage only with a variable actual, A21-D1; the first stage's is `a`).
    assert_eq!(member_ranks("chain").len(), 20);
    // The stages still share their bodies.
    assert!(render("chain", &OptConfig::default()).contains("llg_model_spawn_class("));
}

#[test]
fn processes_with_another_effect_or_a_delay_are_no_members() {
    sim_cli::run_case(
        SUITE,
        "eligibility",
        include_str!("fixtures/sim/combinational/eligibility.out"),
        "INFO: eligibility.sv:54:5: [SIM-001] (tb @ 30 ns) $finish called\n",
        &[],
    );
    assert_eq!(member_ranks("eligibility").len(), 5);
}

#[test]
fn combinational_loops_settle_before_the_logic_behind_them() {
    sim_cli::run_case(
        SUITE,
        "feedback",
        include_str!("fixtures/sim/combinational/feedback.out"),
        "INFO: feedback.sv:33:5: [SIM-001] (tb @ 50 ns) $finish called\n",
        &[],
    );
    // q, qn, both, held and next.
    assert_eq!(member_ranks("feedback").len(), 5);
}

#[test]
fn monitors_strobes_and_forces_see_member_stores() {
    sim_cli::run_case(
        SUITE,
        "observers",
        include_str!("fixtures/sim/combinational/observers.out"),
        "INFO: observers.sv:25:8: [SIM-001] (tb @ 50 ns) $finish called\n",
        &[],
    );
    assert_eq!(member_ranks("observers").len(), 3);
}
