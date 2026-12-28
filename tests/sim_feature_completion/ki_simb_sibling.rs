//! The iterations of one continuous assignment of a generate loop inside one
//! module instance, reading the same storage and storing into one target, are
//! evaluated in one group (`execution::MemberFusion`, decision T1-D19): the
//! group's root computes them, with the intermediates only they read, and
//! stores contiguous parts of one target at once. Every `.out` here is the
//! output of an industry-standard simulator on the same source. The fixture
//! readme says what each source exercises.
use super::sim_cli;
use llg::core::compile::{compile_sources_checked, CompileOpts, OwnedSource};
use llg::core::db::Db;
use llg::sim::codegen::{generate_from_db_with_codegen_options, CodegenOptions, WaveformOptions};

const SUITE: &str = "feature_completion/ki_simb_sibling";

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

/// The groups of `c` (`llg_comb_groups`): for each root's label, the labels
/// of the members it absorbs, sorted; the groups sorted by root label.
fn groups(c: &str) -> Vec<(&str, Vec<&str>)> {
    let labels = member_labels(c);
    let rows = c
        .split_once("llg_comb_groups[")
        .map(|(_, rest)| &rest[rest.find('{').map_or(0, |at| at + 1)..rest.find("};").unwrap_or(0)])
        .unwrap_or("")
        .split([',', '{', '}'])
        .filter_map(|row| row.trim().strip_suffix('u')?.parse::<usize>().ok())
        .collect::<Vec<_>>();
    let mut by_root = std::collections::BTreeMap::<usize, Vec<&str>>::new();
    for pair in rows.chunks(2) {
        by_root.entry(pair[1]).or_default().push(labels[pair[0]]);
    }
    let mut groups = by_root
        .into_iter()
        .map(|(root, mut absorbed)| {
            absorbed.sort_unstable();
            (labels[root], absorbed)
        })
        .collect::<Vec<_>>();
    groups.sort();
    groups
}

/// The number of members `groups` absorbs.
fn absorbed(groups: &[(&str, Vec<&str>)]) -> usize {
    groups.iter().map(|(_, absorbed)| absorbed.len()).sum()
}

/// Each instance's lanes form one group: the four statements of a lane
/// (`t`, `x`, `neg[c]`, `lanes[c*9+:9]`) of all six lanes, rooted by the
/// first iteration of the highest level; the two instances stay apart.
#[test]
fn the_lanes_of_one_instance_form_one_group() {
    let c = render("lanes", CodegenOptions::default());
    let groups = groups(&c);
    assert_eq!(groups.len(), 2, "{groups:?}");
    for (index, (root, members)) in groups.iter().enumerate() {
        let row = format!("tb.u{index}.gen_lane");
        assert!(root.starts_with(&row), "{root}");
        assert_eq!(members.len(), 23, "{members:?}");
        assert!(
            members.iter().all(|label| label.starts_with(&row)),
            "{members:?}"
        );
    }
    // neg and lanes are each stored once per evaluation of a group.
    assert!(c.contains("llg_comb_fuse(llg_comb_groups, 46u);"), "{c}");
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "lanes",
            include_str!("../fixtures/sim/feature_completion/ki_simb_sibling/lanes.out"),
            "INFO: lanes.sv:67:5: [SIM-001] (tb @ 6 ns) $finish called\n",
            &[],
            args,
        );
    }
}

/// The pairs of each level of a reduction tree are siblings; the levels
/// read each other's nets, so the first two levels form one group through
/// the operands they share, and the last pair joins it.
#[test]
fn a_reduction_tree_settles_as_its_pairs_did() {
    let c = render("reduce", CodegenOptions::default());
    assert!(absorbed(&groups(&c)) > 0, "{c}");
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "reduce",
            include_str!("../fixtures/sim/feature_completion/ki_simb_sibling/reduce.out"),
            "INFO: reduce.sv:70:5: [SIM-001] (tb @ 7 ns) $finish called\n",
            &[],
            args,
        );
    }
}

/// Iterations reading a register of their own each wake alone (a change of
/// one register evaluates one iteration); those reading one shared vector
/// form a group. A waiter on one bit sees only that bit's changes.
#[test]
fn iterations_with_storage_of_their_own_stay_apart() {
    let c = render("sparse", CodegenOptions::default());
    let groups = groups(&c);
    assert_eq!(groups.len(), 1, "{groups:?}");
    let (root, members) = &groups[0];
    assert!(root.starts_with("tb.gen_bit[0]"), "{root}");
    assert_eq!(members.len(), 7, "{members:?}");
    sim_cli::run_case_with_args(
        SUITE,
        "sparse",
        include_str!("../fixtures/sim/feature_completion/ki_simb_sibling/sparse.out"),
        "INFO: sparse.sv:47:5: [SIM-001] (tb @ 19 ns) $finish called\n",
        &[],
        &[],
    );
}

/// A loop longer than a group holds splits into groups of consecutive
/// iterations; the iterations of the two branches of a conditional block
/// are statements of their own and store other targets, so they form two
/// groups.
#[test]
fn a_loop_longer_than_a_group_splits_at_the_bound() {
    let c = render("bound", CodegenOptions::default());
    let groups = groups(&c);
    let bit = groups
        .iter()
        .filter(|(root, _)| root.starts_with("tb.gen_bit["))
        .map(|(_, members)| members.len() + 1)
        .collect::<Vec<_>>();
    assert_eq!(bit, [256, 44], "{groups:?}");
    let split = groups
        .iter()
        .filter(|(root, _)| root.starts_with("tb.gen_split["))
        .map(|(root, members)| (*root, members.len() + 1))
        .collect::<Vec<_>>();
    assert_eq!(split.len(), 2, "{groups:?}");
    assert!(split.iter().all(|(_, size)| *size == 10), "{split:?}");
    sim_cli::run_case_with_args(
        SUITE,
        "bound",
        include_str!("../fixtures/sim/feature_completion/ki_simb_sibling/bound.out"),
        "INFO: bound.sv:40:5: [SIM-001] (tb @ 6 ns) $finish called\n",
        &[],
        &[],
    );
}

/// A model with the VPI catalog or waveform support has no groups.
#[test]
fn the_vpi_catalog_and_waveforms_keep_every_iteration() {
    for name in ["lanes", "reduce", "sparse", "bound"] {
        let catalog = render(
            name,
            CodegenOptions {
                vpi: true,
                ..Default::default()
            },
        );
        assert!(groups(&catalog).is_empty(), "{name}");
        let waves = render(
            name,
            CodegenOptions {
                waveform: Some(WaveformOptions {
                    file: "siblings.vcd".to_owned(),
                    depth: 0,
                }),
                ..Default::default()
            },
        );
        assert!(groups(&waves).is_empty(), "{name}");
    }
}
