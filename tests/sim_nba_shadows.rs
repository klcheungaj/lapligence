//! Static nonblocking shadows: a variable whose every write is an
//! untimed nonblocking assignment of one module `always` procedure updates
//! a static shadow that the NBA region commits once per batch
//! (`src/sim/codegen/lowering/statements/nba_shadows.rs`,
//! `src/sim/rt/scheduler/nba_commit.c`) instead of queueing a record per
//! assignment, and so does each cell of an unpacked array whose every write
//! is such an update of an element, from a table of shadows. Every output
//! stays that of the queued records. The fixtures and their expected
//! results: `tests/fixtures/sim/nba_shadows/readme.md`; each runs in both
//! optimizer modes.

use llg::core::compile::{compile_checked, CompileOpts};
use llg::core::db::Db;
use llg::sim::{
    codegen::{generate_from_db_with_codegen_options, CodegenOptions},
    opt::OptConfig,
};

use crate::{sim_cli, sim_harness, vcd};

const SUITE: &str = "nba_shadows";

/// What the model of `stem` does with its nonblocking assignments of
/// packed variables and array elements.
#[derive(Debug, PartialEq, Eq)]
struct Census {
    /// Variables with a shadow.
    shadows: usize,
    /// Assignments that update a shadow.
    shadow_sites: usize,
    /// Arrays with a table of cell shadows.
    element_tables: usize,
    /// Assignments that update a cell's shadow.
    element_sites: usize,
    /// Assignments that queue a record.
    record_sites: usize,
}

impl Census {
    /// A model without element shadows.
    const fn variables(shadows: usize, shadow_sites: usize, record_sites: usize) -> Self {
        Census {
            shadows,
            shadow_sites,
            element_tables: 0,
            element_sites: 0,
            record_sites,
        }
    }
}

/// The census of `stem`, generated with the VPI catalog when `vpi`; it is
/// the same in both optimizer modes.
fn census(stem: &str, vpi: bool) -> Census {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sim/nba_shadows")
        .join(format!("{stem}.sv"));
    let compiled = compile_checked(&CompileOpts {
        files: vec![path.to_string_lossy().into_owned()],
        top: Some("tb".to_owned()),
        ..Default::default()
    })
    .expect("nba_shadows fixture compiles");
    let db = Db::from_slang(&compiled.snapshot).expect("owned nba_shadows database");
    // A narrow tree's assignment calls its store from both of its branches;
    // the call that ends the exact branch (the line before `} else {`) is the
    // same site as the native one.
    let count = |source: &str, needles: &[&str]| {
        let lines: Vec<&str> = source.lines().collect();
        lines
            .iter()
            .enumerate()
            .filter(|(index, line)| {
                needles.iter().any(|needle| line.contains(needle))
                    && lines.get(index + 1).map(|next| next.trim()) != Some("} else {")
            })
            .count()
    };
    let [optimized, unoptimized] = [OptConfig::default(), OptConfig::none()].map(|optimization| {
        let source = generate_from_db_with_codegen_options(
            &db,
            &CodegenOptions {
                optimization,
                vpi,
                ..CodegenOptions::default()
            },
        )
        .expect("nba_shadows emit")
        .model_c;
        // A variable's shadow is declared with its target, a table bare.
        let declarations = |table: bool| {
            source
                .lines()
                .filter_map(|line| line.strip_prefix("static llg_nba_shadow_t "))
                .filter(|rest| rest.ends_with("];") == table)
                .count()
        };
        Census {
            shadows: declarations(false),
            shadow_sites: count(
                &source,
                &[
                    "llg_nba_shadow(",
                    "llg_nba_shadow_v(",
                    "llg_nba_shadow_selected(",
                ],
            ),
            element_tables: declarations(true),
            element_sites: count(
                &source,
                &[
                    "llg_nba_element_shadow(",
                    "llg_nba_element_shadow_v(",
                    "llg_nba_element_shadow_selected(",
                ],
            ),
            record_sites: count(&source, &["llg_nba_after(", "llg_nba_selected_after("]),
        }
    });
    assert_eq!(optimized, unoptimized, "{stem}: census by optimizer mode");
    optimized
}

fn run(stem: &str, expected: &str, finish: &str) {
    sim_cli::run_case(SUITE, stem, expected, finish, &[]);
}

#[test]
fn several_updates_and_selects_commit_once_per_edge() {
    run(
        "updates",
        include_str!("fixtures/sim/nba_shadows/updates.out"),
        "INFO: updates.sv:57:5: [SIM-001] (tb @ 30 ns) $finish called\n",
    );
    // q, r, s, t and p; the two whole updates of q merge (nba_merge.rs),
    // the selects stay nine updates.
    assert_eq!(census("updates", false), Census::variables(5, 10, 0));
}

#[test]
fn waiters_wake_in_the_order_of_the_first_updates() {
    run(
        "order",
        include_str!("fixtures/sim/nba_shadows/order.out"),
        "INFO: order.sv:46:8: [SIM-001] (tb @ 33 ns) $finish called\n",
    );
    // a, b and c; `a`'s first update is overridden across the updates and
    // the blocking store between (nba_merge.rs). The array elements (also
    // written by the initial procedure) and `late` keep their records.
    assert_eq!(census("order", false), Census::variables(3, 3, 4));
}

/// An update that leaves its target as it is takes no place in its batch
/// (T1-D18): a later update of the batch that changes the target commits it
/// there, after the updates issued between, for every kind of shadowed
/// update. The model with the VPI catalog queues a record per update and
/// prints the same.
#[test]
fn an_unchanged_update_takes_no_place_in_its_batch() {
    let expected = include_str!("fixtures/sim/nba_shadows/unchanged.out");
    let finish = "INFO: unchanged.sv:75:9: [SIM-001] (tb @ 100 ns) $finish called\n";
    run("unchanged", expected, finish);
    sim_cli::run_case_with_args(SUITE, "unchanged", expected, finish, &[], &["--vpi"]);
    assert_eq!(
        census("unchanged", false),
        Census {
            shadows: 13,
            shadow_sites: 19,
            element_tables: 3,
            element_sites: 9,
            record_sites: 0,
        }
    );
    assert_eq!(census("unchanged", true), Census::variables(0, 0, 28));
}

/// Updates of variables of 1 to 64 bits store their words into the shadow
/// (`llg_nba_shadow_update_v`), beside a variable wider than 64 bits and the
/// cells of an array: several updates per edge, updates that change a
/// variable and set it back, X and Z bits and signed values commit once per
/// edge, with an update event only where the committed value differs. The
/// model with the VPI catalog queues a record per update and prints the same.
#[test]
fn narrow_updates_commit_their_words_once_per_edge() {
    let expected = include_str!("fixtures/sim/nba_shadows/narrow_words.out");
    let finish = "INFO: narrow_words.sv:129:5: [SIM-001] (tb @ 80 ns) $finish called\n";
    run("narrow_words", expected, finish);
    sim_cli::run_case_with_args(SUITE, "narrow_words", expected, finish, &[], &["--vpi"]);
    // Seven variables, 8 + 14 + 7 + 7 updates by mode less the first of
    // mode 0's two whole updates of `b1`, which merges (nba_merge.rs); the
    // array's cells, 2 + 2 + 1 + 1 updates.
    assert_eq!(
        census("narrow_words", false),
        Census {
            shadows: 7,
            shadow_sites: 35,
            element_tables: 1,
            element_sites: 6,
            record_sites: 0,
        }
    );
}

#[test]
fn procedures_read_each_others_targets_before_the_commit() {
    run(
        "readers",
        include_str!("fixtures/sim/nba_shadows/readers.out"),
        "INFO: readers.sv:31:5: [SIM-001] (tb @ 51 ns) $finish called\n",
    );
    assert_eq!(census("readers", false), Census::variables(6, 6, 0));
}

#[test]
fn sampled_values_and_assertions_see_the_committed_values() {
    run(
        "sampled",
        include_str!("fixtures/sim/nba_shadows/sampled.out"),
        "INFO: sampled.sv:37:5: [SIM-001] (tb @ 80 ns) $finish called\n",
    );
    assert_eq!(census("sampled", false), Census::variables(3, 3, 0));
}

#[test]
fn other_writers_and_consumers_of_each_write_keep_the_records() {
    run(
        "excluded",
        include_str!("fixtures/sim/nba_shadows/excluded.out"),
        "INFO: excluded.sv:72:8: [SIM-001] (tb @ 43 ns) $finish called\n",
    );
    // Only `plain` has a shadow.
    assert_eq!(census("excluded", false), Census::variables(1, 1, 16));
}

/// The VPI catalog lets an application write, delay-write or force any
/// variable: the model keeps every record and prints the same.
#[test]
fn a_model_with_the_vpi_catalog_keeps_the_records() {
    sim_cli::run_case_with_args(
        SUITE,
        "updates",
        include_str!("fixtures/sim/nba_shadows/updates.out"),
        "INFO: updates.sv:57:5: [SIM-001] (tb @ 30 ns) $finish called\n",
        &[],
        &["--vpi"],
    );
    // A model with the catalog counts statements, so the two whole updates
    // of `q` do not merge either.
    assert_eq!(census("updates", true), Census::variables(0, 0, 11));
}

/// The default dump records a variable's value at the end of a time step
/// (S47-D14), the committed value of its shadow. The per-delta dump records
/// each write (S47-D15), so that model keeps the records and their
/// intermediate values.
#[test]
fn waveforms_record_the_committed_values() {
    for &optimized in sim_harness::optimizer_modes() {
        for (deltas, at_five) in [
            (false, vec!["00010011"]),
            (true, vec!["00010010", "00010011"]),
        ] {
            let mut args = vec!["--wave", "w.vcd"];
            if deltas {
                args.push("--wave-deltas");
            }
            let (directory, output) =
                sim_cli::run_case_keeping_dir(SUITE, "updates", optimized, &args, &[]);
            let label = format!("updates, optimized={optimized}, deltas={deltas}");
            assert!(output.status.success(), "{label}: {output:?}");
            let text = std::fs::read_to_string(directory.path().join("w.vcd"))
                .unwrap_or_else(|error| panic!("{label}: w.vcd: {error}"));
            let dump = vcd::parse(&text).unwrap_or_else(|error| panic!("{label}: {error}"));
            let changes = dump.changes_of("tb.q");
            let at = |time: u64| {
                changes
                    .iter()
                    .filter(|(at, _)| *at == time)
                    .map(|(_, value)| value.as_str())
                    .collect::<Vec<_>>()
            };
            assert_eq!(at(5), at_five, "{label}: {changes:?}");
            assert_eq!(
                dump.step_values("tb.q"),
                [
                    (0, "00000000"),
                    (5, "00010011"),
                    (15, "10110101"),
                    (25, "01010111")
                ]
                .map(|(time, value)| (time, value.to_owned())),
                "{label}"
            );
        }
    }
}

#[test]
fn element_updates_commit_once_per_cell_and_edge() {
    run(
        "elements",
        include_str!("fixtures/sim/nba_shadows/elements.out"),
        "INFO: elements.sv:75:5: [SIM-001] (tb @ 40 ns) $finish called\n",
    );
    // m, s, w, big and two; every element update updates a cell's shadow.
    assert_eq!(
        census("elements", false),
        Census {
            shadows: 0,
            shadow_sites: 0,
            element_tables: 5,
            element_sites: 13,
            record_sites: 0,
        }
    );
}

#[test]
fn element_waiters_wake_in_the_order_of_the_first_updates() {
    run(
        "element_order",
        include_str!("fixtures/sim/nba_shadows/element_order.out"),
        "INFO: element_order.sv:47:8: [SIM-001] (tb @ 33 ns) $finish called\n",
    );
    // a, b and m; n (also written by the initial procedure) keeps its
    // records.
    assert_eq!(
        census("element_order", false),
        Census {
            shadows: 2,
            shadow_sites: 2,
            element_tables: 1,
            element_sites: 4,
            record_sites: 2,
        }
    );
}

#[test]
fn sampled_element_values_see_the_committed_cells() {
    run(
        "element_sampled",
        include_str!("fixtures/sim/nba_shadows/element_sampled.out"),
        "INFO: element_sampled.sv:33:5: [SIM-001] (tb @ 60 ns) $finish called\n",
    );
    assert_eq!(
        census("element_sampled", false),
        Census {
            shadows: 0,
            shadow_sites: 0,
            element_tables: 1,
            element_sites: 3,
            record_sites: 0,
        }
    );
}

#[test]
fn other_element_writers_and_consumers_keep_the_records() {
    run(
        "element_excluded",
        include_str!("fixtures/sim/nba_shadows/element_excluded.out"),
        "INFO: element_excluded.sv:66:8: [SIM-001] (tb @ 33 ns) $finish called\n",
    );
    // Only `plain` has a table.
    assert_eq!(
        census("element_excluded", false),
        Census {
            shadows: 0,
            shadow_sites: 0,
            element_tables: 1,
            element_sites: 1,
            record_sites: 13,
        }
    );
}

/// With the VPI catalog every element update queues its record and the
/// model prints the same.
#[test]
fn a_model_with_the_vpi_catalog_keeps_the_element_records() {
    sim_cli::run_case_with_args(
        SUITE,
        "elements",
        include_str!("fixtures/sim/nba_shadows/elements.out"),
        "INFO: elements.sv:75:5: [SIM-001] (tb @ 40 ns) $finish called\n",
        &[],
        &["--vpi"],
    );
    assert_eq!(census("elements", true), Census::variables(0, 0, 13));
}

/// The default dump records a cell's committed value once per edge; the
/// per-delta dump keeps the records and records each write of the cell.
#[test]
fn waveforms_record_the_committed_cells() {
    for &optimized in sim_harness::optimizer_modes() {
        for (deltas, at_five) in [
            (false, vec!["00010011"]),
            (true, vec!["00010010", "00010011"]),
        ] {
            let mut args = vec!["--wave", "w.vcd"];
            if deltas {
                args.push("--wave-deltas");
            }
            let (directory, output) =
                sim_cli::run_case_keeping_dir(SUITE, "elements", optimized, &args, &[]);
            let label = format!("elements, optimized={optimized}, deltas={deltas}");
            assert!(output.status.success(), "{label}: {output:?}");
            let text = std::fs::read_to_string(directory.path().join("w.vcd"))
                .unwrap_or_else(|error| panic!("{label}: w.vcd: {error}"));
            let dump = vcd::parse(&text).unwrap_or_else(|error| panic!("{label}: {error}"));
            // The dump spells the element name's brackets as `$5B` and `$5D`.
            let changes = dump.changes_of("tb.m$5B0$5D");
            let at = |time: u64| {
                changes
                    .iter()
                    .filter(|(at, _)| *at == time)
                    .map(|(_, value)| value.as_str())
                    .collect::<Vec<_>>()
            };
            assert_eq!(at(5), at_five, "{label}: {changes:?}");
            assert_eq!(
                dump.step_values("tb.m$5B0$5D"),
                [
                    (0, "00000000"),
                    (5, "00010011"),
                    (15, "10110100"),
                    (25, "01010110"),
                    (35, "10101001")
                ]
                .map(|(time, value)| (time, value.to_owned())),
                "{label}"
            );
        }
    }
}

/// Cells of one array that different procedures update at constant indices
/// keep shadows of their own (a generate loop's stages, two procedures of
/// the testbench), in a table of only those cells; a combinationally stored
/// cell and an array also updated at a run-time index keep the ordinary
/// stores. The model with the VPI catalog queues a record per update and
/// prints the same, and both dump the same committed cells.
#[test]
fn constant_cells_of_different_procedures_keep_their_own_shadows() {
    let expected = include_str!("fixtures/sim/nba_shadows/cells.out");
    let finish = "INFO: cells.sv:60:8: [SIM-001] (tb @ 121 ns) $finish called\n";
    run("cells", expected, finish);
    sim_cli::run_case_with_args(SUITE, "cells", expected, finish, &[], &["--vpi"]);
    // `pair` and the `pipe` of each of the three instances; the stages share
    // one body, `pair[0]`'s narrow tree is one site. `mixed` keeps its two.
    assert_eq!(
        census("cells", false),
        Census {
            shadows: 0,
            shadow_sites: 0,
            element_tables: 4,
            element_sites: 3,
            record_sites: 2,
        }
    );
    assert_eq!(census("cells", true), Census::variables(0, 0, 5));
    for &optimized in sim_harness::optimizer_modes() {
        let dumps = [&["--wave", "w.vcd"][..], &["--wave", "w.vcd", "--vpi"][..]].map(|args| {
            let (directory, output) =
                sim_cli::run_case_keeping_dir(SUITE, "cells", optimized, args, &[]);
            let label = format!("cells {args:?}, optimized={optimized}");
            assert!(output.status.success(), "{label}: {output:?}");
            let text = std::fs::read_to_string(directory.path().join("w.vcd"))
                .unwrap_or_else(|error| panic!("{label}: w.vcd: {error}"));
            let dump = vcd::parse(&text).unwrap_or_else(|error| panic!("{label}: {error}"));
            ["tb.u0.pipe$5B1$5D", "tb.u0.pipe$5B3$5D", "tb.pair$5B0$5D"]
                .map(|cell| dump.step_values(cell))
        });
        assert!(
            dumps[0].iter().all(|values| values.len() > 5),
            "optimized={optimized}: {:?}",
            dumps[0]
        );
        assert_eq!(dumps[0], dumps[1], "optimized={optimized}");
    }
}
