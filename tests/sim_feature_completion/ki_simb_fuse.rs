//! A combinational member whose only output one other member of its module
//! instance reads, and nothing else observes, is absorbed into that reader
//! (`execution::MemberFusion`): the reader computes the member's value
//! itself, and the member only relays its mark once the reader has started.
//! `pairs.out` and `observers.out` are the output of an industry-standard
//! simulator on the same source; `order.out` is llg's order of waiters
//! behind one level of the logic (decision T1-D15), which the fused model
//! keeps. The fixture readme says what each source exercises.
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

/// The labels of the member table rows of `c` that relay their mark, sorted.
fn relayed(c: &str) -> Vec<&str> {
    let table = c
        .split_once("llg_comb_members[")
        .map(|(_, rest)| &rest[..rest.find("};").unwrap_or(rest.len())])
        .unwrap_or("");
    let mut labels = table
        .lines()
        .filter(|row| row.trim_end().ends_with("u },") && row.matches("u, ").count() == 1)
        .filter_map(|row| row.split("\"").nth(1))
        .collect::<Vec<_>>();
    labels.sort_unstable();
    labels
}

/// Each intermediate that one assignment of its instance reads alone, and
/// that is the only result of another assignment it reads, is absorbed: the
/// intermediates of a module instantiated three times, of a generate block,
/// of a 72-bit chain, three converting intermediates, a part-selected one,
/// one an `always_comb` reads, the two same-level ones of `od` and a net.
/// Kept: the intermediate with two readers, the one read by an assignment
/// declared before it, and those whose reader also reads another
/// assignment's result (`sh.sum`, `nt.v`).
#[test]
fn single_reader_intermediates_are_absorbed_inside_their_instance() {
    let c = render("pairs", CodegenOptions::default());
    assert_eq!(
        relayed(&c),
        [
            "tb.c72.assign",
            "tb.c8a.assign",
            "tb.c8b.assign",
            "tb.cv.assign",
            "tb.cv.assign",
            "tb.cv.assign",
            "tb.g[0].assign",
            "tb.g[1].assign",
            "tb.g[2].assign",
            "tb.nt.assign",
            "tb.od.assign",
            "tb.od.assign",
            "tb.sh.assign",
            "tb.sh.assign",
        ],
        "{c}"
    );
    // Each reader absorbs one intermediate and starts with its own body.
    assert_eq!(c.matches(", LLG_COMB_ABSORBS)) goto").count(), 14, "{c}");
}

/// Only the intermediate of `ctl` is absorbed: the others are observed by
/// `$monitor`, a hierarchical reference, `force`, an assertion, a sampled
/// value, a wait and a port connection.
#[test]
fn every_observer_keeps_the_intermediate() {
    let c = render("observers", CodegenOptions::default());
    assert_eq!(relayed(&c), ["tb.ctl.assign"], "{c}");
}

/// A model with the VPI catalog or waveform support absorbs nothing.
#[test]
fn the_vpi_catalog_and_waveforms_keep_every_intermediate() {
    for name in ["pairs", "observers", "order"] {
        let catalog = render(
            name,
            CodegenOptions {
                vpi: true,
                ..Default::default()
            },
        );
        assert!(relayed(&catalog).is_empty(), "{name}: {catalog}");
        assert!(!catalog.contains("LLG_COMB_ABSORBS"), "{name}");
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
        assert!(relayed(&waves).is_empty(), "{name}: {waves}");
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

/// The waiters behind one level of the logic run in the order of before:
/// an absorbed member's relay queues its reader where its store did.
#[test]
fn waiters_behind_one_level_keep_their_order() {
    let c = render("order", CodegenOptions::default());
    assert_eq!(relayed(&c), ["tb.od.assign", "tb.od.assign"], "{c}");
    sim_cli::run_case_with_args(
        SUITE,
        "order",
        include_str!("../fixtures/sim/feature_completion/ki_simb_fuse/order.out"),
        "INFO: order.sv:41:8: [SIM-001] (tb @ 6 ns) $finish called\n",
        &[],
        &[],
    );
}
