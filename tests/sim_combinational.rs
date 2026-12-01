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

/// The runtime's `LLG_COMB_DIRECT`: the member stores each target once.
const DIRECT: u32 = 1 << 31;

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
        .map(|entry| entry.trim_end_matches('u').parse().expect("a rank"))
        .collect()
}

/// How many processes of `stem` are members, and how many of them store
/// each target once. The table must be the same with and without
/// optimization and hold every rank of `1..=members` once.
fn members(stem: &str) -> (usize, usize) {
    let optimized = rank_table(&render(stem, &OptConfig::default()));
    let plain = rank_table(&render(stem, &OptConfig::none()));
    assert_eq!(
        optimized, plain,
        "{stem}: ranks differ between optimizer modes"
    );
    let direct = optimized
        .iter()
        .filter(|entry| **entry & DIRECT != 0)
        .count();
    let mut ranks = optimized
        .into_iter()
        .map(|entry| entry & !DIRECT)
        .filter(|rank| *rank != 0)
        .collect::<Vec<_>>();
    ranks.sort_unstable();
    assert_eq!(
        ranks,
        (1..=ranks.len() as u32).collect::<Vec<_>>(),
        "{stem}: every rank once"
    );
    (ranks.len(), direct)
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
    // One assignment without a call: each stage's `o`, `r` and the links.
    assert_eq!(members("chain"), (20, 10));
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
    // All but the latch, whose statement is an `if`, are one assignment.
    assert_eq!(members("eligibility"), (5, 4));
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
    // q, qn, both, held and next; `held` repeats its store while its own
    // target changes.
    assert_eq!(members("feedback"), (5, 4));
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
    assert_eq!(members("observers"), (3, 3));
}
