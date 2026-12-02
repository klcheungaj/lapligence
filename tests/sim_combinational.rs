//! Combinational members (decision T1-D15): processes that only compute
//! stores from what they are sensitive to run before the Active queue, in
//! dependency order. The fixtures and their expected values:
//! `tests/fixtures/sim/combinational/readme.md`.
use llg::core::compile::{compile_checked, CompileOpts};
use llg::core::db::Db;
use llg::sim::{
    codegen::{generate_from_db_with_codegen_options, CodegenOptions},
    opt::OptConfig,
};

use crate::sim_cli;

const SUITE: &str = "combinational";

fn render(stem: &str, options: &OptConfig) -> String {
    render_model(stem, options, false)
}

/// The model of `stem`; with `vpi` it keeps the VPI catalog, as `--vpi`
/// does, and so counts the statements of its procedures.
fn render_model(stem: &str, options: &OptConfig, vpi: bool) -> String {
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
    generate_from_db_with_codegen_options(
        &db,
        &CodegenOptions {
            optimization: *options,
            vpi,
            ..CodegenOptions::default()
        },
    )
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

/// The highest rank the model passes to `llg_comb_ranks_begin`.
fn highest_rank(source: &str) -> u32 {
    let call = "llg_comb_ranks_begin(llg_comb_rank_table, ";
    let start = source.find(call).expect("the model registers its ranks") + call.len();
    let arguments = &source[start..];
    let end = arguments.find(')').expect("end of the call");
    let (_, highest) = arguments[..end]
        .split_once(", ")
        .expect("a count and the highest rank");
    highest
        .trim_end_matches('u')
        .parse()
        .expect("the highest rank")
}

/// How many processes of `stem` are members, how many of them store each
/// target once, and the highest rank. The table must be the same with and
/// without optimization, use every rank from 1 to the highest, and the model
/// must pass that highest rank to the runtime.
fn members(stem: &str) -> (usize, usize, u32) {
    members_of(stem, false)
}

/// [`members`] for the model with or without the VPI catalog.
fn members_of(stem: &str, vpi: bool) -> (usize, usize, u32) {
    let source = render_model(stem, &OptConfig::default(), vpi);
    let optimized = rank_table(&source);
    let plain = rank_table(&render_model(stem, &OptConfig::none(), vpi));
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
    let members = ranks.len();
    ranks.sort_unstable();
    ranks.dedup();
    assert_eq!(
        ranks,
        (1..=ranks.len() as u32).collect::<Vec<_>>(),
        "{stem}: every rank up to the highest is in use"
    );
    let highest = highest_rank(&source);
    assert_eq!(ranks.len() as u32, highest, "{stem}: highest rank");
    (members, direct, highest)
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
    // Each member reads what the one before it writes: a rank each.
    assert_eq!(members("chain"), (20, 10, 20));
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
    // No member reads what another writes: one rank.
    assert_eq!(members("eligibility"), (5, 4, 1));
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
    assert_eq!(members("feedback"), (5, 4, 3));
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
    assert_eq!(members("observers"), (3, 3, 3));
}

#[test]
fn members_wait_behind_the_processes_still_starting() {
    sim_cli::run_case(
        SUITE,
        "start",
        include_str!("fixtures/sim/combinational/start.out"),
        "INFO: start.sv:20:14: [SIM-001] (tb @ 2 ns) $finish called\n",
        &[],
    );
    assert_eq!(members("start"), (2, 2, 1));
}

#[test]
fn waiters_on_an_input_read_the_new_outputs_of_its_members() {
    sim_cli::run_case(
        SUITE,
        "waiters",
        include_str!("fixtures/sim/combinational/waiters.out"),
        "INFO: waiters.sv:37:8: [SIM-001] (tb @ 12 ns) $finish called\n",
        &[],
    );
    // The three procedures of `tb`, each stage's assignment and procedure,
    // and the link of the second stage's input, whose actual is a net (the
    // first stage's shares `a`, A21-D1). All but the latch, whose statement
    // is an `if`, are one assignment. The second stage's output stands four
    // members behind the first stage's assignment: five ranks.
    assert_eq!(members("waiters"), (8, 7, 5));
}

#[test]
fn procedures_that_count_their_statements_stay_members() {
    // A model that keeps the VPI catalog counts statements: a counter stands
    // in front of every statement of a procedure, also in front of the event
    // control of `always @* zs = ~a`. The order must not depend on it.
    sim_cli::run_case_with_args(
        SUITE,
        "waiters",
        include_str!("fixtures/sim/combinational/waiters.out"),
        "INFO: waiters.sv:37:8: [SIM-001] (tb @ 12 ns) $finish called\n",
        &[],
        &["--vpi"],
    );
    // The eight members of the model without the catalog, and three more
    // links: with the catalog every port is a continuous assignment (A21-D1),
    // so the first stage's input and both outputs have one. A procedure that
    // counts is not one assignment: the two assignments and the four links
    // are. Link, assignment, procedure and link per stage: eight ranks.
    assert_eq!(members_of("waiters", true), (11, 6, 8));
}
