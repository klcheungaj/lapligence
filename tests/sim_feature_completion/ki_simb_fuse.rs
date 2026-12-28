//! Combinational logic of one module instance whose intermediates nothing
//! but that logic reads is evaluated in groups (`execution::MemberFusion`,
//! decision T1-D17): a group's root computes its intermediates itself once
//! the time-0 hold is over, and what they read marks the root. `pairs.out`,
//! `groups.out`, `nets.out`, `cells.out` and `observers.out` are the output
//! of an industry-standard simulator on the same source; `order.out` and
//! `time_zero.out` are llg's (decisions T1-D17 and T1-D15). The fixture
//! readme says what each source exercises.
use super::sim_cli;
use llg::core::compile::{compile_sources_checked, CompileOpts, OwnedSource};
use llg::core::db::Db;
use llg::sim::codegen::{generate_from_db_with_codegen_options, CodegenOptions, WaveformOptions};

const SUITE: &str = "feature_completion/ki_simb_fuse";

/// The model C of the fixture `name` (top `tb`) with `options`.
fn render(name: &str, options: CodegenOptions) -> String {
    let path = format!(
        "{}/tests/fixtures/sim/{SUITE}/{name}.sv",
        env!("CARGO_MANIFEST_DIR")
    );
    let source = std::fs::read_to_string(&path).expect("fixture source");
    let compiled = compile_sources_checked(
        &[OwnedSource::compilation_unit(format!("{name}.sv"), &source)],
        &CompileOpts {
            top: Some("tb".to_owned()),
            ..Default::default()
        },
    )
    .expect("valid fixture");
    let database = Db::from_slang(&compiled.snapshot).expect("owned database");
    generate_from_db_with_codegen_options(&database, &options)
        .expect("fixture emits C")
        .model_c
}

/// The member table rows of `c` (`llg_comb_members`): each row's label.
fn member_labels(c: &str) -> Vec<&str> {
    let table = c
        .split_once("llg_comb_members[")
        .map(|(_, rest)| &rest[..rest.find("};").unwrap_or(rest.len())])
        .unwrap_or("");
    table
        .lines()
        .filter(|row| row.trim_end().ends_with("u },"))
        .filter_map(|row| row.split("\"").nth(1))
        .collect()
}

/// The groups of `c` (`llg_comb_groups`): the labels of the absorbed members,
/// sorted, and the number of roots.
fn groups(c: &str) -> (Vec<&str>, usize) {
    let labels = member_labels(c);
    let rows = c
        .split_once("llg_comb_groups[")
        .map(|(_, rest)| &rest[rest.find('{').map_or(0, |at| at + 1)..rest.find("};").unwrap_or(0)])
        .unwrap_or("")
        .split([',', '{', '}'])
        .filter_map(|row| row.trim().strip_suffix('u')?.parse::<usize>().ok())
        .collect::<Vec<_>>();
    let mut absorbed = rows
        .chunks(2)
        .map(|pair| labels[pair[0]])
        .collect::<Vec<_>>();
    absorbed.sort_unstable();
    let mut roots = rows.chunks(2).map(|pair| pair[1]).collect::<Vec<_>>();
    roots.sort_unstable();
    roots.dedup();
    (absorbed, roots.len())
}

/// The intermediates of chains of modules instantiated three times and of a
/// generate block, three converting ones, two read by one assignment, a
/// part-selected one, one an `always_comb` reads, the two same-level ones of
/// `od`, one read by an assignment declared before it and three nets are
/// absorbed; the generate block's three iterations form one group (decision
/// T1-D19). Kept: the intermediate with readers in two groups.
#[test]
fn intermediates_join_the_group_of_their_readers() {
    let c = render("pairs", CodegenOptions::default());
    let (absorbed, roots) = groups(&c);
    assert_eq!(
        absorbed,
        [
            "tb.c72.assign",
            "tb.c8a.assign",
            "tb.c8b.assign",
            "tb.cv.assign",
            "tb.cv.assign",
            "tb.cv.assign",
            "tb.g[0].assign",
            "tb.g[1].assign",
            "tb.g[1].assign",
            "tb.g[2].assign",
            "tb.g[2].assign",
            "tb.lt.assign",
            "tb.nt.assign",
            "tb.nt.assign",
            "tb.nt.assign",
            "tb.od.assign",
            "tb.od.assign",
            "tb.sh.assign",
            "tb.sh.assign",
            "tb.sh.assign",
            "tb.sh.assign",
        ],
        "{c}"
    );
    assert_eq!(roots, 15, "{c}");
    // Each root evaluates its group once the runtime has fused it.
    assert_eq!(
        c.matches("if (LLG_CO_LIKELY(llg_comb_fused)) {").count(),
        15,
        "{c}"
    );
    assert!(c.contains("llg_comb_fuse(llg_comb_groups, 21u);"), "{c}");
}

/// A tree with an intermediate read twice, a two-state and a signed
/// intermediate, a chain longer than one group holds (two groups) and a wide
/// intermediate of an `always_comb` root are absorbed; the shapes of `kp`
/// keep theirs.
#[test]
fn chains_and_trees_become_groups() {
    let c = render("groups", CodegenOptions::default());
    let (absorbed, roots) = groups(&c);
    let mut expected = vec!["tb.tr.assign"; 4];
    expected.extend(["tb.tp.assign"; 2]);
    expected.extend(["tb.lc.assign"; 18]);
    expected.push("tb.wd.assign");
    expected.sort_unstable();
    assert_eq!(absorbed, expected, "{c}");
    // tr, tp's two outputs, lc's two groups and wd.
    assert_eq!(roots, 6, "{c}");
}

/// Only the intermediate of `ctl` is absorbed: the others are observed by
/// `$monitor`, a hierarchical reference, `force`, an assertion, a sampled
/// value, a wait and a port connection.
#[test]
fn every_observer_keeps_the_intermediate() {
    let c = render("observers", CodegenOptions::default());
    assert_eq!(groups(&c), (vec!["tb.ctl.assign"], 1), "{c}");
}

/// A model with the VPI catalog or waveform support has no groups.
#[test]
fn the_vpi_catalog_and_waveforms_keep_every_intermediate() {
    for name in [
        "pairs",
        "groups",
        "nets",
        "cells",
        "observers",
        "order",
        "time_zero",
    ] {
        let catalog = render(
            name,
            CodegenOptions {
                vpi: true,
                ..Default::default()
            },
        );
        assert_eq!(groups(&catalog), (Vec::new(), 0), "{name}: {catalog}");
        assert!(!catalog.contains("llg_comb_fused"), "{name}");
        let waves = render(
            name,
            CodegenOptions {
                waveform: Some(WaveformOptions {
                    file: "fuse.vcd".to_owned(),
                    depth: 0,
                }),
                ..Default::default()
            },
        );
        assert_eq!(groups(&waves), (Vec::new(), 0), "{name}: {waves}");
    }
}

#[test]
fn absorbed_intermediates_settle_as_before() {
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "pairs",
            include_str!("../fixtures/sim/feature_completion/ki_simb_fuse/pairs.out"),
            "INFO: pairs.sv:146:5: [SIM-001] (tb @ 7 ns) $finish called\n",
            &[],
            args,
        );
    }
}

#[test]
fn observed_intermediates_are_seen_as_before() {
    sim_cli::run_case_with_args(
        SUITE,
        "observers",
        include_str!("../fixtures/sim/feature_completion/ki_simb_fuse/observers.out"),
        "INFO: observers.sv:74:5: [SIM-001] (tb @ 35 ns) $finish called\n",
        &[],
        &[],
    );
}

/// Two groups of one level are evaluated in the order of the first writes
/// of their inputs (decision T1-D17), and so do the waiters on their outputs
/// run.
#[test]
fn groups_of_one_level_run_in_the_order_of_their_inputs() {
    let c = render("order", CodegenOptions::default());
    assert_eq!(groups(&c), (vec!["tb.od.assign", "tb.od.assign"], 2), "{c}");
    sim_cli::run_case_with_args(
        SUITE,
        "order",
        include_str!("../fixtures/sim/feature_completion/ki_simb_fuse/order.out"),
        "INFO: order.sv:41:8: [SIM-001] (tb @ 6 ns) $finish called\n",
        &[],
        &[],
    );
}

#[test]
fn groups_settle_as_their_members_did() {
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "groups",
            include_str!("../fixtures/sim/feature_completion/ki_simb_fuse/groups.out"),
            "INFO: groups.sv:147:5: [SIM-001] (tb @ 16 ns) $finish called\n",
            &[],
            args,
        );
    }
}

/// A plain wire joins the group of its reader; nets of a resolving type and
/// a net driven with strengths keep their own evaluation, so their readers
/// see the resolved value.
#[test]
fn resolved_nets_keep_their_evaluation() {
    let c = render("nets", CodegenOptions::default());
    assert_eq!(groups(&c), (vec!["tb.n.assign"], 1), "{c}");
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "nets",
            include_str!("../fixtures/sim/feature_completion/ki_simb_fuse/nets.out"),
            "INFO: nets.sv:52:5: [SIM-001] (tb @ 6 ns) $finish called\n",
            &[],
            args,
        );
    }
}

/// A member that writes a net-array cell keeps its evaluation: readers also
/// reach the cell through its array. Only the plain wire `u` joins a group.
#[test]
fn net_array_cells_keep_their_evaluation() {
    let c = render("cells", CodegenOptions::default());
    assert_eq!(groups(&c), (vec!["tb.assign"], 1), "{c}");
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "cells",
            include_str!("../fixtures/sim/feature_completion/ki_simb_fuse/cells.out"),
            "INFO: cells.sv:61:5: [SIM-001] (tb @ 13 ns) $finish called\n",
            &[],
            args,
        );
    }
}

/// Time 0 is that of the members evaluated one by one: the output with
/// groups is the output of the model without them (`--vpi` has none).
#[test]
fn time_zero_is_that_of_the_members() {
    let c = render("time_zero", CodegenOptions::default());
    assert_eq!(groups(&c), (vec!["tb.lt.assign", "tb.tw.assign"], 2), "{c}");
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "time_zero",
            include_str!("../fixtures/sim/feature_completion/ki_simb_fuse/time_zero.out"),
            "INFO: time_zero.sv:49:8: [SIM-001] (tb @ 4 ns) $finish called\n",
            &[],
            args,
        );
    }
}
