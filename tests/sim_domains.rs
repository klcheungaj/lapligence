//! Clock domains (decision T1-D16): the plain clocked processes that arm one
//! event list wait as one process and run back to back in declaration order
//! when it fires. The fixtures and their expected values:
//! `tests/fixtures/sim/domains/readme.md`.
use llg::core::compile::{compile_checked, CompileOpts};
use llg::core::db::Db;
use llg::sim::{
    codegen::{generate_from_db_with_codegen_options, CodegenOptions},
    opt::OptConfig,
};

use crate::sim_cli;

const SUITE: &str = "domains";

/// The model of `stem`; with `vpi` it keeps the VPI catalog, as `--vpi`
/// does.
fn render(stem: &str, options: &OptConfig, vpi: bool) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sim/domains")
        .join(format!("{stem}.sv"));
    let compiled = compile_checked(&CompileOpts {
        files: vec![path.to_string_lossy().into_owned()],
        top: Some("tb".to_owned()),
        ..Default::default()
    })
    .expect("domain fixture compiles");
    let db = Db::from_slang(&compiled.snapshot).expect("owned domain database");
    generate_from_db_with_codegen_options(
        &db,
        &CodegenOptions {
            optimization: *options,
            vpi,
            ..CodegenOptions::default()
        },
    )
    .expect("domain emit")
    .model_c
}

/// The startup processes the model marks as members (bit i of the table is
/// spawn i), and the number of startup processes the table describes; `None`
/// when the model has no table.
fn member_table(source: &str) -> Option<(Vec<usize>, usize)> {
    let start = source.find("llg_domain_member_table[")?;
    let body = &source[start..];
    let open = body.find('{').expect("member table initializer");
    let close = body.find("};").expect("member table end");
    let members = body[open + 1..close]
        .split(',')
        .map(str::trim)
        .filter(|word| !word.is_empty())
        .map(|word| {
            let hex = word
                .strip_prefix("UINT64_C(0x")
                .and_then(|word| word.strip_suffix(')'))
                .expect("a 64-bit table word");
            u64::from_str_radix(hex, 16).expect("a hexadecimal word")
        })
        .enumerate()
        .flat_map(|(index, word)| {
            (0..64)
                .filter(move |bit| (word >> bit) & 1 == 1)
                .map(move |bit| index * 64 + bit)
        })
        .collect();
    let call = "llg_domain_members_begin(llg_domain_member_table, ";
    let at = source.find(call).expect("the model registers its members") + call.len();
    let count = source[at..]
        .split(['u', ')'])
        .next()
        .and_then(|count| count.parse().ok())
        .expect("the startup process count");
    Some((members, count))
}

/// How many startup processes of `stem` are members, the same in both
/// optimizer modes; a model with the VPI catalog has none.
fn members(stem: &str) -> usize {
    let mut counts = Vec::new();
    for options in [OptConfig::default(), OptConfig::none()] {
        let (members, spawns) =
            member_table(&render(stem, &options, false)).expect("the model has members");
        assert!(members.iter().all(|&member| member < spawns), "{stem}");
        counts.push(members.len());
    }
    assert_eq!(counts[0], counts[1], "{stem}: both optimizer modes");
    assert_eq!(
        member_table(&render(stem, &OptConfig::default(), true)),
        None,
        "{stem}: no members with the VPI catalog"
    );
    counts[0]
}

#[test]
fn processes_on_both_edges_run_in_declaration_order_across_instances() {
    sim_cli::run_case(
        SUITE,
        "edges",
        include_str!("fixtures/sim/domains/edges.out"),
        "INFO: edges.sv:37:5: [SIM-001] (tb @ 41 ns) $finish called\n",
        &[],
    );
    // Three in the testbench and three in each stage.
    assert_eq!(members("edges"), 12);
}

#[test]
fn edge_lists_form_one_domain_per_list() {
    sim_cli::run_case(
        SUITE,
        "lists",
        include_str!("fixtures/sim/domains/lists.out"),
        "INFO: lists.sv:37:5: [SIM-001] (tb @ 45 ns) $finish called\n",
        &[],
    );
    assert_eq!(members("lists"), 7);
}

#[test]
fn the_last_declared_writer_of_a_target_updates_it_last() {
    sim_cli::run_case(
        SUITE,
        "updates",
        include_str!("fixtures/sim/domains/updates.out"),
        "INFO: updates.sv:44:5: [SIM-001] (tb @ 30 ns) $finish called\n",
        &[],
    );
    // All but the $strobe procedure and the initial procedures.
    assert_eq!(members("updates"), 6);
}

#[test]
fn processes_another_process_could_observe_stay_out() {
    sim_cli::run_case(
        SUITE,
        "excluded",
        include_str!("fixtures/sim/domains/excluded.out"),
        "INFO: excluded.sv:50:5: [SIM-001] (tb @ 55 ns) $finish called\n",
        &[],
    );
    // member1, member2, the store of q, the two processes on the divided
    // clock and the reader on the other edge.
    assert_eq!(members("excluded"), 6);
}

#[test]
fn four_state_and_vector_clocks_wake_their_domains_on_their_edges() {
    sim_cli::run_case(
        SUITE,
        "xz_clock",
        include_str!("fixtures/sim/domains/xz_clock.out"),
        "INFO: xz_clock.sv:47:8: [SIM-001] (tb @ 23 ns) $finish called\n",
        &[],
    );
    assert_eq!(members("xz_clock"), 8);
}
