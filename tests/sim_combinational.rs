//! Combinational members (decision T1-D15): processes that only compute
//! stores from what they are sensitive to become model functions that one
//! settle pass evaluates before the Active queue, in dependency order. The
//! fixtures and their expected values:
//! `tests/fixtures/sim/combinational/readme.md`.
use llg::core::compile::{compile_checked, CompileOpts};
use llg::core::db::Db;
use llg::sim::{
    codegen::{generate_from_db_with_codegen_options, CodeCoverageKinds, CodegenOptions},
    opt::OptConfig,
};

use crate::sim_cli;

const SUITE: &str = "combinational";

fn render(stem: &str, options: &OptConfig) -> String {
    render_model(stem, options, Model::Plain)
}

/// What the model of a fixture keeps besides the design.
#[derive(Clone, Copy)]
enum Model {
    Plain,
    /// The VPI catalog, as `--vpi` keeps it: procedures are threads.
    Vpi,
    /// Statement coverage (`--code-coverage=statement`): a counter stands in
    /// front of every statement of a procedure.
    Statements,
}

/// The model of `stem`.
fn render_model(stem: &str, options: &OptConfig, model: Model) -> String {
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
            vpi: matches!(model, Model::Vpi),
            code_coverage: CodeCoverageKinds {
                statement: matches!(model, Model::Statements),
                toggle: false,
            },
            ..CodegenOptions::default()
        },
    )
    .expect("combinational emit")
    .model_c
}

/// The rows of the model's member table (`llg_comb_members`): each member's
/// function and rank, in table order. A model without members has none.
fn member_rows(source: &str) -> Vec<(String, u32)> {
    let Some(start) = source.find("static const llg_comb_member_t llg_comb_members[") else {
        return Vec::new();
    };
    let body = &source[start..];
    let open = body.find("{\n").expect("member table initializer");
    let close = body.find("};").expect("member table end");
    body[open + 2..close]
        .lines()
        .map(|row| {
            let row = row
                .trim()
                .strip_prefix("{ ")
                .and_then(|row| row.strip_suffix(" },"))
                .expect("a member row");
            let (function, rest) = row.split_once(", ").expect("a function");
            let (_, rank) = rest.rsplit_once(", ").expect("a rank");
            (
                function.to_owned(),
                rank.trim_end_matches('u').parse().expect("a rank"),
            )
        })
        .collect()
}

/// The highest rank the model passes to `llg_comb_register`.
fn highest_rank(source: &str) -> u32 {
    let call = "llg_comb_register(llg_comb_members, ";
    let start = source.find(call).expect("the model registers its members") + call.len();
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

/// How many processes of `stem` are members and the highest rank. The ranks
/// must be the same with and without optimization, use every rank from 1 to
/// the highest, and the model must pass that highest rank to the runtime.
fn members(stem: &str) -> (usize, u32) {
    members_of(stem, Model::Plain)
}

/// [`members`] for the model that keeps `model`.
fn members_of(stem: &str, model: Model) -> (usize, u32) {
    let source = render_model(stem, &OptConfig::default(), model);
    let ranks = |source: &str| {
        member_rows(source)
            .into_iter()
            .map(|(_, rank)| rank)
            .collect::<Vec<_>>()
    };
    let optimized = ranks(&source);
    let plain = ranks(&render_model(stem, &OptConfig::none(), model));
    assert_eq!(
        optimized, plain,
        "{stem}: ranks differ between optimizer modes"
    );
    let members = optimized.len();
    let mut ranks = optimized;
    ranks.sort_unstable();
    ranks.dedup();
    assert_eq!(
        ranks,
        (1..=ranks.len() as u32).collect::<Vec<_>>(),
        "{stem}: every rank up to the highest is in use"
    );
    let highest = highest_rank(&source);
    assert_eq!(ranks.len() as u32, highest, "{stem}: highest rank");
    (members, highest)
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
    // Each member reads what the one before it writes: a rank each.
    assert_eq!(members("chain"), (20, 20));
    // The stages still share their bodies: every member but `r`, the three
    // of each stage and the four links, runs a shared member function.
    let source = render("chain", &OptConfig::default());
    let shared = member_rows(&source)
        .into_iter()
        .filter(|(function, _)| function.starts_with("llg_shared_body_"))
        .count();
    assert_eq!(shared, 19, "{source}");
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
    // No member reads what another writes: one rank.
    assert_eq!(members("eligibility"), (5, 1));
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
    assert_eq!(members("feedback"), (5, 3));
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

#[test]
fn a_finish_at_start_leaves_member_runners_queued() {
    sim_cli::run_case(
        SUITE,
        "finish_at_start",
        include_str!("fixtures/sim/combinational/finish_at_start.out"),
        "INFO: finish_at_start.sv:9:5: [SIM-001] (tb @ 0 ns) $finish called\n",
        &[],
    );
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
    assert_eq!(members("start"), (2, 1));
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
    // first stage's shares `a`, A21-D1). The second stage's output stands
    // four members behind the first stage's assignment: five ranks.
    assert_eq!(members("waiters"), (8, 5));
}

#[test]
fn procedures_that_count_their_statements_stay_members() {
    // Statement coverage puts a counter in front of every statement of a
    // procedure, also in front of the event control of `always @* zs = ~a`.
    // The order must not depend on it.
    sim_cli::run_case_with_args(
        SUITE,
        "waiters",
        include_str!("fixtures/sim/combinational/waiters.out"),
        "INFO: waiters.sv:37:8: [SIM-001] (tb @ 12 ns) $finish called\n",
        &[],
        &["--code-coverage=statement"],
    );
    assert_eq!(members_of("waiters", Model::Statements), (8, 5));
}

#[test]
fn procedures_of_a_model_with_the_vpi_catalog_stay_threads() {
    // A procedure is a VPI thread (37.40): its start, resumes and end are
    // callbacks (38.36.1), which a member function would not take. With the
    // catalog every port is a continuous assignment (A21-D1), so the first
    // stage's input and both outputs have a link; the members are the two
    // assignments and the four links. A link behind a procedure reads
    // storage no member writes: ranks 1 to 3 per stage pair.
    let source = render_model("waiters", &OptConfig::default(), Model::Vpi);
    assert!(
        member_rows(&source)
            .iter()
            .all(|(function, _)| !function.contains("_proc_")),
        "{source}"
    );
    assert_eq!(members_of("waiters", Model::Vpi).0, 6);
    // The waiters and the procedures are ordinary processes: the order of
    // their wakes is the order of Active events (4.7), and the lines are
    // llg's for that order.
    sim_cli::run_case_with_args(
        SUITE,
        "waiters",
        include_str!("fixtures/sim/combinational/waiters_vpi.out"),
        "INFO: waiters.sv:37:8: [SIM-001] (tb @ 12 ns) $finish called\n",
        &[],
        &["--vpi"],
    );
}

#[test]
fn slice_stores_reach_the_readers_of_any_part() {
    sim_cli::run_case(
        SUITE,
        "slices",
        include_str!("fixtures/sim/combinational/slices.out"),
        "INFO: slices.sv:49:5: [SIM-001] (tb @ 5 ns) $finish called\n",
        &[],
    );
    // Per iteration the two slice assignments, the lane's assignment and its
    // two links, and the five readers; `always @(hi)` names its event and is
    // no member. Slice, input link, lane, output link, reader: five ranks.
    assert_eq!(members("slices"), (25, 5));
    // The lanes and links of the four iterations share their functions. The
    // slice assignments of `g` are siblings (decision T1-D19): the first
    // iteration of each roots their group with a function of its own, and
    // three absorbed iterations are fewer than a body is shared for.
    let source = render("slices", &OptConfig::default());
    let shared = member_rows(&source)
        .into_iter()
        .filter(|(function, _)| function.starts_with("llg_shared_body_"))
        .count();
    assert_eq!(shared, 12, "{source}");
}

#[test]
fn assignments_reading_a_port_through_an_alias_view_are_members() {
    sim_cli::run_case(
        SUITE,
        "alias_readers",
        include_str!("fixtures/sim/combinational/alias_readers.out"),
        "INFO: alias_readers.sv:22:5: [SIM-001] (tb @ 3 ns) $finish called\n",
        &[],
    );
    // `bus = src` and the assignment of each decoder, whose port reads a
    // slice of `bus` through an alias view. `bus` is a plain group, whose
    // store refreshes the views at once, so the decoders rank above it.
    assert_eq!(members("alias_readers"), (3, 2));
}

#[test]
fn a_member_does_not_see_what_its_own_evaluation_wrote() {
    sim_cli::run_case(
        SUITE,
        "self_writes",
        include_str!("fixtures/sim/combinational/self_writes.out"),
        "INFO: self_writes.sv:31:5: [SIM-001] (tb @ 4 ns) $finish called\n",
        &[],
    );
    // The counting assignment reads `calls` through its function and writes
    // it; it stays a member, and `seen` still follows `calls`.
    assert_eq!(members("self_writes").0, 2);
}

#[test]
fn a_member_takes_its_static_process_seed_at_its_start() {
    sim_cli::run_case(
        SUITE,
        "random_seeds",
        include_str!("fixtures/sim/combinational/random_seeds.out"),
        "INFO: random_seeds.sv:25:5: [SIM-001] (tb @ 1 ns) $finish called\n",
        &[],
    );
    // The assignment of `with_member` is a member; the delayed one of
    // `with_process` is a process.
    assert_eq!(members("random_seeds").0, 1);
}

#[test]
fn a_release_reestablishes_a_member_target_at_once() {
    sim_cli::run_case(
        SUITE,
        "release",
        include_str!("fixtures/sim/combinational/release.out"),
        "INFO: release.sv:40:8: [SIM-001] (tb @ 10 ns) $finish called\n",
        &[],
    );
    assert_eq!(members("release").0, 4);
}

#[test]
fn continuous_assignments_into_array_cells_store_member_outputs() {
    sim_cli::run_case(
        SUITE,
        "array_cells",
        include_str!("fixtures/sim/combinational/array_cells.out"),
        "INFO: array_cells.sv:65:5: [SIM-001] (tb @ 8 ns) $finish called\n",
        &[],
    );
    // The three assignments and the `always_comb` of `tb`, the four
    // assignments of each stage and the links of its two ports.
    assert_eq!(members("array_cells"), (18, 8));
    for options in [OptConfig::default(), OptConfig::none()] {
        let source = render("array_cells", &options);
        // Every member names the cells it stores at a constant index as its
        // outputs and stores them as a member. Without optimization the
        // stages index `s` by their generate variable, a run-time index, so
        // their chain's shared body publishes through the ordinary write.
        let descriptions = source
            .lines()
            .filter(|line| line.contains("if (llg_comb_describe(describe,"))
            .collect::<Vec<_>>();
        assert_eq!(descriptions.len(), 13, "{source}");
        let without_outputs = descriptions
            .iter()
            .filter(|line| line.contains(", NULL, 0u, "))
            .count();
        assert_eq!(
            without_outputs,
            usize::from(options == OptConfig::none()),
            "{source}"
        );
        for store in [
            "llg_comb_store(&G_tb_wide[1ULL], ",
            "llg_comb_store_bits_v(&G_tb_parts[1ULL], ",
            "llg_comb_store_v(&G_tb_out[0ULL], ",
            "llg_comb_store_v(&G_tb_two[2ULL], ",
        ] {
            assert!(source.contains(store), "{store}\n{source}");
        }
    }
}

#[test]
fn members_wait_only_on_what_their_folded_evaluation_reads() {
    sim_cli::run_case(
        SUITE,
        "folded",
        include_str!("fixtures/sim/combinational/folded.out"),
        "INFO: folded.sv:28:5: [SIM-001] (tb @ 12 ns) $finish called\n",
        &[],
    );
    // By output: the signals of the dependencies its member's description
    // names.
    let dependencies = |source: &str, output: &str| {
        let line = source
            .lines()
            .find(|line| {
                line.contains("if (llg_comb_describe(describe,")
                    && line.contains(&format!("{{ &G_tb_{output} }}"))
            })
            .unwrap_or_else(|| panic!("a member stores {output}\n{source}"));
        ["phase", "count"]
            .into_iter()
            .filter(|signal| line.contains(&format!(".sig = &G_tb_{signal}")))
            .collect::<Vec<_>>()
    };
    let optimized = render("folded", &OptConfig::default());
    assert_eq!(dependencies(&optimized, "en"), Vec::<&str>::new());
    assert_eq!(dependencies(&optimized, "sel"), ["count"]);
    assert_eq!(dependencies(&optimized, "mix"), ["count"]);
    // An `always @*` procedure waits first: it keeps every dependency.
    assert_eq!(dependencies(&optimized, "star"), ["phase"]);
    let unoptimized = render("folded", &OptConfig::none());
    assert_eq!(dependencies(&unoptimized, "en"), ["phase"]);
    assert_eq!(dependencies(&unoptimized, "sel"), ["phase", "count"]);
    assert_eq!(dependencies(&unoptimized, "mix"), ["phase", "count"]);
}
