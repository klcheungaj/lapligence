//! SIM-046: coverage queries, options, the coverage database and the
//! coverage control API (IEEE 1800-2009 §§19.7-19.11, 20.14, 40.3). Every
//! expected count and percentage is derived by hand in the fixture readme;
//! positive cases run in both optimizer modes on the legacy,
//! compact/portable and compact/GMP value backends.
use super::sim_cli;
use std::path::Path;
use std::process::Output;

const SUITE: &str = "feature_completion/sim_046";

fn assert_stdout(label: &str, output: &Output, expected: &str) {
    assert!(
        output.status.success(),
        "{label}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "{label}");
}

/// The run-time messages of a run's stderr ([`super::sim_harness::runtime_messages`]).
fn llg_messages(output: &Output) -> Vec<String> {
    super::sim_harness::runtime_messages(&String::from_utf8_lossy(&output.stderr))
}

#[test]
fn options_names_and_two_argument_queries_follow_19_7_and_19_8() {
    let expected = include_str!("../fixtures/sim/feature_completion/sim_046/options.out");
    sim_cli::run_case_checked_matrix(SUITE, "options", &[], &|label, output| {
        assert_stdout(label, output, expected);
        assert!(llg_messages(output).is_empty(), "{label}");
    });
}

/// A two-argument query whose result is discarded still stores the bin
/// numbers (19.8): the call is not dropped with its value.
#[test]
fn discarded_two_argument_queries_store_their_counts() {
    let expected = include_str!("../fixtures/sim/feature_completion/sim_046/discarded_counts.out");
    sim_cli::run_case_checked_matrix(SUITE, "discarded_counts", &[], &|label, output| {
        assert_stdout(label, output, expected);
        assert!(llg_messages(output).is_empty(), "{label}");
    });
}

/// The coverage databases left in a run directory, sorted.
fn database_files(directory: &Path) -> Vec<String> {
    let mut files = std::fs::read_dir(directory)
        .expect("run directory")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(".db"))
        .collect::<Vec<_>>();
    files.sort();
    files
}

/// Runs of one model in one directory, in both optimizer modes on every
/// value backend: `run(optimized, envs)` returns the databases left and the
/// outputs. Every run must succeed silently; the concatenated standard
/// output must equal `expected` and the directory must hold exactly `files`.
type SavedRuns<'a> = &'a dyn Fn(bool, &[(&str, &str)]) -> (Vec<String>, Vec<Output>);

fn check_saved_runs(case: &str, expected: &str, files: &[&str], run: SavedRuns) {
    for optimized in [false, true] {
        for (backend, controls) in sim_cli::backend_matrix() {
            let envs = controls
                .iter()
                .map(|(name, value)| (*name, value.as_str()))
                .collect::<Vec<_>>();
            let (left, outputs) = run(optimized, &envs);
            let label = format!("{SUITE}/{case}, {backend}, optimized={optimized}");
            let mut stdout = String::new();
            for output in &outputs {
                assert!(
                    output.status.success(),
                    "{label}: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
                assert!(llg_messages(output).is_empty(), "{label}");
                stdout.push_str(&String::from_utf8_lossy(&output.stdout));
            }
            assert_eq!(stdout, expected, "{label}");
            assert_eq!(left, files, "{label}");
        }
    }
}

#[test]
fn saved_runs_load_and_merge_into_type_coverage() {
    // The third run sets no database name, so it saves nothing; the first
    // two leave exactly their files.
    check_saved_runs(
        "database",
        include_str!("../fixtures/sim/feature_completion/sim_046/database.out"),
        &["cov.db", "cov2.db"],
        &|optimized, envs| {
            let (directory, outputs) = sim_cli::run_case_sequence(
                SUITE,
                "database",
                optimized,
                envs,
                &[],
                &[(&[], &["+first"]), (&[], &["+second"]), (&[], &["+third"])],
            );
            (database_files(directory.path()), outputs)
        },
    );
}

#[test]
fn saved_transition_bins_read_their_arguments_when_loaded() {
    check_saved_runs(
        "db_trans_args",
        include_str!("../fixtures/sim/feature_completion/sim_046/db_trans_args.out"),
        &["t.db"],
        &|optimized, envs| {
            let (directory, outputs) = sim_cli::run_case_sequence(
                SUITE,
                "db_trans_args",
                optimized,
                envs,
                &[],
                &[(&[], &["+first"]), (&[], &["+second"])],
            );
            (database_files(directory.path()), outputs)
        },
    );
}

#[test]
fn saved_crosses_and_instances_merge_across_runs() {
    check_saved_runs(
        "db_cross",
        include_str!("../fixtures/sim/feature_completion/sim_046/db_cross.out"),
        &["x.db", "y.db"],
        &|optimized, envs| {
            let (directory, outputs) = sim_cli::run_case_sequence(
                SUITE,
                "db_cross",
                optimized,
                envs,
                &[],
                &[(&[], &["+first"]), (&[], &["+second"]), (&[], &["+third"])],
            );
            (database_files(directory.path()), outputs)
        },
    );
}

/// FNV-1a 64, the checksum of the database format (readme.md).
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn u32_at(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}

/// A database with `payload` (its sections, each framed by a u64 byte
/// length) and the header of `template` (its version, sections and schema
/// hashes), framed and checksummed as the format says.
fn database_with_payload(template: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut bytes = template[..32].to_vec();
    bytes.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    bytes.extend_from_slice(payload);
    let checksum = fnv1a(&bytes);
    bytes.extend_from_slice(&checksum.to_le_bytes());
    bytes
}

/// The type options of the `db_errors` model: type `g`, one coverpoint,
/// all declared defaults.
fn db_errors_type_options() -> Vec<u8> {
    type_options_block(&[("g", 1, 100, 0, "", &[(1, 100, "")])])
}

/// The single record of the `db_errors` database `good` (one type `g`, one
/// record of one automatic coverpoint without transitions): its bytes and
/// the offset of its first counter entry's bin index within them.
fn single_record(good: &[u8]) -> (Vec<u8>, usize) {
    assert_eq!(&good[..8], b"LLGCOVDB");
    assert_eq!(u32_at(good, 12), 1, "only the functional section");
    assert_eq!(u64_at(good, 32) as usize, good.len() - 48);
    let payload = &good[48..good.len() - 8];
    assert_eq!(u64_at(good, 40) as usize, payload.len());
    assert_eq!(u32_at(payload, 0), 1, "one type");
    let name = u32_at(payload, 4);
    assert_eq!(u32_at(payload, 8 + name), 1, "one record");
    let options = db_errors_type_options();
    assert!(payload.ends_with(&options), "type options last");
    let record = payload[12 + name..payload.len() - options.len()].to_vec();
    // hash, name, comment, five options, two flags, slots, items
    let mut at = 8;
    at += 4 + u32_at(&record, at);
    at += 4 + u32_at(&record, at);
    at += 40 + 2;
    assert_eq!(u32_at(&record, at), 0, "no argument slots");
    at += 4;
    assert_eq!(u32_at(&record, at), 1, "one coverpoint");
    at += 4;
    // weight, goal, at_least, has_at_least, auto_bin_max, comment, entries
    at += 24 + 1 + 8;
    at += 4 + u32_at(&record, at);
    assert_eq!(u64_at(&record, at), 1, "one counter entry");
    (record, at + 8)
}

/// A framed functional section of type `g` holding `records`, then the
/// model's type options.
fn functional_payload(records: &[&[u8]]) -> Vec<u8> {
    let mut body = 1u32.to_le_bytes().to_vec();
    body.extend_from_slice(&1u32.to_le_bytes());
    body.push(b'g');
    body.extend_from_slice(&(records.len() as u32).to_le_bytes());
    for record in records {
        body.extend_from_slice(record);
    }
    body.extend_from_slice(&db_errors_type_options());
    let mut payload = (body.len() as u64).to_le_bytes().to_vec();
    payload.extend_from_slice(&body);
    payload
}

/// The type options block that ends a version 2 functional section: per
/// type its name, weight, goal, merge_instances and comment, then per item
/// weight, goal and comment (`src/sim/rt/coverage/database.c`).
type TypeOptions<'a> = (&'a str, i64, i64, u8, &'a str, &'a [(i64, i64, &'a str)]);

fn type_options_block(types: &[TypeOptions]) -> Vec<u8> {
    let text = |bytes: &mut Vec<u8>, value: &str| {
        bytes.extend_from_slice(&(value.len() as u32).to_le_bytes());
        bytes.extend_from_slice(value.as_bytes());
    };
    let mut bytes = (types.len() as u32).to_le_bytes().to_vec();
    for (name, weight, goal, merge, comment, items) in types {
        text(&mut bytes, name);
        bytes.extend_from_slice(&weight.to_le_bytes());
        bytes.extend_from_slice(&goal.to_le_bytes());
        bytes.push(*merge);
        text(&mut bytes, comment);
        bytes.extend_from_slice(&(items.len() as u32).to_le_bytes());
        for (weight, goal, comment) in *items {
            bytes.extend_from_slice(&weight.to_le_bytes());
            bytes.extend_from_slice(&goal.to_le_bytes());
            text(&mut bytes, comment);
        }
    }
    bytes
}

/// S46-D15: a database saves the type options in effect at the save, and a
/// load adds the saved counts but applies none of them; a database in the
/// format version 1 (no type options) loads the same way (readme.md).
#[test]
fn saved_type_options_round_trip_and_version_one_databases_still_load() {
    let expected = include_str!("../fixtures/sim/feature_completion/sim_046/db_type_options.out");
    // The runs that load: everything after the first run's four lines.
    let old_expected = expected.split_inclusive('\n').skip(4).collect::<String>();
    let block = type_options_block(&[
        (
            "g",
            3,
            90,
            1,
            "g saved",
            &[(4, 80, "p saved"), (1, 100, "")],
        ),
        ("h", 2, 100, 0, "", &[(1, 100, "")]),
    ]);
    for optimized in [false, true] {
        let label = format!("{SUITE}/db_type_options, optimized={optimized}");
        let (directory, outputs) = sim_cli::run_case_sequence(
            SUITE,
            "db_type_options",
            optimized,
            &[],
            &[],
            &[(&[], &[]), (&[], &["+load=t.db"])],
        );
        let stdout: String = outputs
            .iter()
            .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
            .collect();
        assert_eq!(stdout, expected, "{label}");
        for output in &outputs {
            assert!(output.status.success(), "{label}");
            assert!(llg_messages(output).is_empty(), "{label}");
        }
        // The saved file: version 2, the functional section only, ending
        // with the type options in effect at the save.
        let saved = std::fs::read(directory.path().join("t.db")).expect("saved database");
        assert_eq!(&saved[..8], b"LLGCOVDB");
        assert_eq!(u32_at(&saved, 8), 2, "{label}: format version");
        assert_eq!(
            u32_at(&saved, 12),
            1,
            "{label}: only the functional section"
        );
        let section = &saved[48..saved.len() - 8];
        assert_eq!(u64_at(&saved, 40) as usize, section.len(), "{label}");
        assert!(section.ends_with(&block), "{label}: type options block");
        // The same run in version 1: no type options block.
        let records = &section[..section.len() - block.len()];
        let mut payload = (records.len() as u64).to_le_bytes().to_vec();
        payload.extend_from_slice(records);
        let mut old = database_with_payload(&saved, &payload);
        old[8..12].copy_from_slice(&1u32.to_le_bytes());
        let checksum = fnv1a(&old[..old.len() - 8]);
        let at = old.len() - 8;
        old[at..].copy_from_slice(&checksum.to_le_bytes());
        let (_rerun, outputs) = sim_cli::run_case_sequence(
            SUITE,
            "db_type_options",
            optimized,
            &[],
            &[("old.db", &old)],
            &[(&[], &["+load=old.db"])],
        );
        assert!(outputs[0].status.success(), "{label}: version 1");
        assert!(llg_messages(&outputs[0]).is_empty(), "{label}: version 1");
        assert_eq!(
            String::from_utf8_lossy(&outputs[0].stdout),
            old_expected,
            "{label}: version 1"
        );
        // Type options that do not fit the model, or a negative weight,
        // reject the whole file: no record and no option changes.
        let block_at = 48 + records.len();
        let mut renamed = saved.clone();
        assert_eq!(renamed[block_at + 8], b'g');
        renamed[block_at + 8] = b'x';
        let mut negative = saved.clone();
        negative[block_at + 9..block_at + 17].copy_from_slice(&(-1i64).to_le_bytes());
        for (case, mut bytes, reason) in [
            (
                "renamed type",
                renamed,
                "the type options do not match the model's covergroup types",
            ),
            ("negative weight", negative, "a type has invalid options"),
        ] {
            let at = bytes.len() - 8;
            let checksum = fnv1a(&bytes[..at]);
            bytes[at..].copy_from_slice(&checksum.to_le_bytes());
            let (_rerun, outputs) = sim_cli::run_case_sequence(
                SUITE,
                "db_type_options",
                optimized,
                &[],
                &[("bad.db", &bytes)],
                &[(&[], &["+load=bad.db"])],
            );
            let label = format!("{label}, {case}");
            assert_eq!(outputs[0].status.code(), Some(1), "{label}");
            assert_eq!(
                String::from_utf8_lossy(&outputs[0].stdout),
                include_str!("../fixtures/sim/feature_completion/sim_046/db_type_options_bad.out"),
                "{label}"
            );
            assert_eq!(
                llg_messages(&outputs[0]),
                [format!(
                    "ERROR: db_type_options.sv:38:7: [SIM-010] (tb @ 0 ps) $load_coverage_db: coverage database `bad.db` was not loaded: {reason}; no coverage changed"
                )],
                "{label}"
            );
        }
    }
}

#[test]
fn corrupt_and_foreign_databases_change_nothing() {
    let error = |reason: &str| {
        format!(
            "ERROR: db_errors.sv:21:40: [SIM-010] (tb @ 0 ps) $load_coverage_db: coverage database `bad.db` was not loaded: {reason}; no coverage changed"
        )
    };
    for optimized in [false, true] {
        let label = format!("{SUITE}/db_errors, optimized={optimized}");
        let (directory, outputs) = sim_cli::run_case_sequence(
            SUITE,
            "db_errors",
            optimized,
            &[],
            &[],
            &[(&[], &["+save=good.db"])],
        );
        assert_stdout(&label, &outputs[0], "type 1 16 6.250000\n");
        let good = std::fs::read(directory.path().join("good.db")).expect("saved database");
        let (record, bin_at) = single_record(&good);
        // A valid second record under another name, then one whose counter
        // lies outside its 16 bins.
        let mut other = record.clone();
        let name_at = 12;
        assert_eq!(&other[name_at..name_at + 6], b"tb.g#1");
        other[name_at..name_at + 6].copy_from_slice(b"other1");
        other[bin_at..bin_at + 8].copy_from_slice(&5u64.to_le_bytes());
        let mut outside = record.clone();
        outside[bin_at..bin_at + 8].copy_from_slice(&16u64.to_le_bytes());
        let valid = database_with_payload(&good, &functional_payload(&[&record, &other]));
        let mut flipped = good.clone();
        flipped[58] ^= 1;
        let mut future = good.clone();
        future[8..12].copy_from_slice(&3u32.to_le_bytes());
        let mut unknown_section = good.clone();
        // Bits 1, 2, 4, 8 and 16 are the functional, assertion, FSM,
        // statement and toggle sections.
        unknown_section[12] |= 32;
        let mut overlong = functional_payload(&[&record]);
        let frame = u64_at(&overlong, 0) + 1;
        overlong[..8].copy_from_slice(&frame.to_le_bytes());
        let mut trailing = functional_payload(&[&record]);
        trailing.push(0);
        let frame = u64_at(&trailing, 0) + 1;
        trailing[..8].copy_from_slice(&frame.to_le_bytes());
        let cases: Vec<(&str, Vec<u8>, String)> = vec![
            ("two valid records", valid, String::new()),
            (
                "truncated",
                good[..30].to_vec(),
                error("the file is not an llg coverage database"),
            ),
            (
                "flipped bit",
                flipped,
                error("the checksum does not match (the file is corrupt)"),
            ),
            (
                "future version",
                future,
                error("the database version is not supported"),
            ),
            (
                "unknown section",
                unknown_section,
                error("the database has unknown sections"),
            ),
            (
                "missing checksum byte",
                good[..good.len() - 1].to_vec(),
                error("the file length does not match its header"),
            ),
            (
                "section longer than the payload",
                database_with_payload(&good, &overlong),
                error("the database sections are malformed"),
            ),
            (
                "trailing section data",
                database_with_payload(&good, &trailing),
                error("the functional section has trailing data"),
            ),
            (
                "foreign magic",
                [b"NOTCOVDB".as_slice(), &good[8..]].concat(),
                error("the file is not an llg coverage database"),
            ),
            (
                "counter outside its bins",
                database_with_payload(&good, &functional_payload(&[&other, &outside])),
                error("a counter is outside its bins"),
            ),
        ];
        for (case, bytes, message) in cases {
            let (_rerun, outputs) = sim_cli::run_case_sequence(
                SUITE,
                "db_errors",
                optimized,
                &[],
                &[("bad.db", &bytes)],
                &[(&[], &["+load=bad.db"])],
            );
            let output = &outputs[0];
            let label = format!("{label}, {case}");
            if message.is_empty() {
                // Both records published: the second one is its own member.
                assert_stdout(&label, output, "type 2 32 6.250000\n");
                continue;
            }
            assert_eq!(output.status.code(), Some(1), "{label}");
            // Nothing was published: the earlier valid record is not counted.
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                "type 1 16 6.250000\n",
                "{label}"
            );
            assert_eq!(llg_messages(output), [message], "{label}");
        }
        // The same database read by a model whose coverpoint is narrower.
        let (_rerun, outputs) = sim_cli::run_case_sequence(
            SUITE,
            "db_errors",
            optimized,
            &[],
            &[("bad.db", &good)],
            &[(&["-G", "W=3"], &["+load=bad.db"])],
        );
        assert_eq!(outputs[0].status.code(), Some(1), "{label}");
        assert_eq!(
            String::from_utf8_lossy(&outputs[0].stdout),
            "type 1 8 12.500000\n",
            "{label}"
        );
        assert_eq!(
            llg_messages(&outputs[0]),
            [error("it was saved by a model with different covergroups")],
            "{label}"
        );
        // A missing database, and one in a directory that does not exist.
        let (rerun, outputs) = sim_cli::run_case_sequence(
            SUITE,
            "db_errors",
            optimized,
            &[],
            &[],
            &[(&[], &["+load=missing.db", "+save=nodir/x.db"])],
        );
        assert_eq!(outputs[0].status.code(), Some(1), "{label}");
        let messages = llg_messages(&outputs[0]);
        assert_eq!(messages.len(), 2, "{label}: {messages:?}");
        assert!(
            messages[0].starts_with(
                "ERROR: db_errors.sv:21:40: [SIM-010] (tb @ 0 ps) $load_coverage_db: coverage database `missing.db` was not loaded: "
            ),
            "{label}: {messages:?}"
        );
        assert!(
            messages[1].starts_with(
                "ERROR: [SIM-010] (0 ps) end of simulation: coverage database `nodir/x.db` was not saved: "
            ),
            "{label}: {messages:?}"
        );
        // Neither the database nor its temporary file was left behind.
        let left = std::fs::read_dir(rerun.path())
            .expect("run directory")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".db") || name.starts_with("nodir"))
            .collect::<Vec<_>>();
        assert!(left.is_empty(), "{label}: {left:?}");
    }
}

/// A procedural `option.auto_bin_max` write is ignored with a located
/// lowering warning in every assignment form; its right-hand side still runs
/// (S46-D16).
#[test]
fn auto_bin_max_writes_are_ignored_with_a_warning() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/sim_046/auto_bin_max_write.out");
    let ignored = "procedural write of option.auto_bin_max is ignored: the automatic bins are fixed when the covergroup is constructed (IEEE 1800-2009 19.7)";
    let lines = ["24:5", "25:5", "26:5", "27:5", "28:7", "30:7", "39:14"];
    sim_cli::run_case_checked_matrix(SUITE, "auto_bin_max_write", &[], &|label, output| {
        assert_stdout(label, output, expected);
        assert!(llg_messages(output).is_empty(), "{label}");
        let warnings =
            super::sim_harness::listed_warnings(&String::from_utf8_lossy(&output.stderr))
                .iter()
                .map(|warning| {
                    warning
                        .split_once("auto_bin_max_write.sv:")
                        .map_or(warning.as_str(), |(_, rest)| rest)
                        .to_owned()
                })
                .collect::<Vec<_>>();
        let expected_warnings = lines
            .iter()
            .map(|line| format!("{line} {ignored}"))
            .collect::<Vec<_>>();
        assert_eq!(warnings, expected_warnings, "{label}");
    });
}

#[test]
fn definition_only_options_and_partial_counts_are_rejected() {
    sim_cli::reject_case(
        SUITE,
        "neg_option_definition",
        "neg_option_definition.sv:10:27 the 'per_instance' option cannot be modified outside of the covergroup definition",
    );
    sim_cli::reject_case(
        SUITE,
        "neg_auto_bin_max",
        "neg_auto_bin_max.sv:13:35 the 'auto_bin_max' option cannot be modified outside of the covergroup definition",
    );
    sim_cli::reject_case(
        SUITE,
        "neg_type_strobe",
        "neg_type_strobe.sv:10:27 the 'strobe' option cannot be modified outside of the covergroup definition",
    );
    sim_cli::reject_case(
        SUITE,
        "neg_option_compound",
        "neg_option_compound.sv:11:5 option.weight can only be written by a plain blocking assignment (llg limitation)",
    );
    sim_cli::reject_case(
        SUITE,
        "neg_coverage_scope",
        "neg_coverage_scope.sv:10:68 expected module instance",
    );
    sim_cli::reject_case(
        SUITE,
        "neg_count_args",
        "neg_count_args.sv:12:9 `get_inst_coverage` takes either no arguments or both covered and total bin arguments (IEEE 1800-2009 19.8)",
    );
}

/// The assertion section of a database: per item, in table order,
/// (attempts, successes, vacuous, failures, disabled, killed).
fn assertion_counters(bytes: &[u8]) -> Vec<[u64; 6]> {
    assert_eq!(&bytes[..8], b"LLGCOVDB");
    let sections = u32_at(bytes, 12);
    assert_ne!(sections & 2, 0, "an assertion section");
    let mut at = 40;
    if sections & 1 != 0 {
        at += 8 + u64_at(bytes, at) as usize;
    }
    let length = u64_at(bytes, at) as usize;
    let items = u32_at(bytes, at + 8);
    assert_eq!(length, 4 + items * 48, "section length");
    let first = at + 12;
    (0..items)
        .map(|item| std::array::from_fn(|counter| u64_at(bytes, first + item * 48 + counter * 8)))
        .collect()
}

/// The `assertions` run's counters, in elaboration order (readme.md).
const ASSERTION_COUNTERS: [[u64; 6]; 12] = [
    [4, 3, 0, 1, 0, 0], // checks::check.pk
    [5, 2, 2, 1, 0, 0], // tb.u1.p
    [5, 2, 0, 0, 0, 0], // tb.u1.c
    [5, 1, 4, 0, 0, 0], // tb.u1.s
    [7, 2, 2, 0, 2, 1], // tb.u2.p
    [7, 2, 0, 0, 2, 1], // tb.u2.c
    [7, 0, 3, 0, 2, 2], // tb.u2.s
    [8, 3, 0, 0, 0, 0], // tb.cs
    [4, 3, 0, 1, 0, 0], // tb.im
    [4, 1, 0, 0, 0, 0], // tb.ic
    [4, 1, 0, 0, 0, 0], // tb.dc
    [1, 0, 0, 1, 0, 0], // tb.im2
];

#[test]
fn assertion_coverage_counts_selects_and_merges_across_runs() {
    let expected = include_str!("../fixtures/sim/feature_completion/sim_046/assertions.out");
    let doubled = ASSERTION_COUNTERS.map(|row| row.map(|count| 2 * count));
    for optimized in [false, true] {
        for (backend, controls) in sim_cli::backend_matrix() {
            let envs = controls
                .iter()
                .map(|(name, value)| (*name, value.as_str()))
                .collect::<Vec<_>>();
            let (directory, outputs) = sim_cli::run_case_sequence(
                SUITE,
                "assertions",
                optimized,
                &envs,
                &[],
                &[(&[], &[]), (&[], &["+merge"])],
            );
            let label = format!("{SUITE}/assertions, {backend}, optimized={optimized}");
            let mut stdout = String::new();
            for output in &outputs {
                assert!(
                    output.status.success(),
                    "{label}: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
                assert!(llg_messages(output).is_empty(), "{label}");
                stdout.push_str(&String::from_utf8_lossy(&output.stdout));
            }
            assert_eq!(stdout, expected, "{label}");
            let first = std::fs::read(directory.path().join("acov.db")).expect("acov.db");
            assert_eq!(assertion_counters(&first), ASSERTION_COUNTERS, "{label}");
            // The second run merged the first run's counters, then counted
            // the same run again.
            let second = std::fs::read(directory.path().join("acov2.db")).expect("acov2.db");
            assert_eq!(assertion_counters(&second), doubled, "{label}");
        }
    }
}

#[test]
fn coverage_control_status_values_follow_table_40_1() {
    let expected = include_str!("../fixtures/sim/feature_completion/sim_046/control.out");
    sim_cli::run_case_checked_matrix(SUITE, "control", &[], &|label, output| {
        assert_stdout(label, output, expected);
        assert!(llg_messages(output).is_empty(), "{label}");
    });
    // Unavailable kinds and a bad type save nothing.
    let (directory, outputs) =
        sim_cli::run_case_sequence(SUITE, "control", false, &[], &[], &[(&[], &[])]);
    assert_stdout("control files", &outputs[0], expected);
    assert!(directory.path().join("c.db").exists());
    assert!(!directory.path().join("never.db").exists());
}

#[test]
fn failed_assertion_merges_change_no_counter() {
    let error = |name: &str, reason: &str| {
        format!(
            "ERROR: merge_errors.sv:15:29: [SIM-010] (tb @ 0 ps) $coverage_merge: coverage database `{name}` was not merged: {reason}; no coverage changed"
        )
    };
    let one = vec![[1, 1, 0, 0, 0, 0]; 2];
    for optimized in [false, true] {
        let label = format!("{SUITE}/merge_errors, optimized={optimized}");
        let (directory, outputs) = sim_cli::run_case_sequence(
            SUITE,
            "merge_errors",
            optimized,
            &[],
            &[],
            &[
                (&[], &["+save=good.db"]),
                (&[], &["+merge=good.db", "+save=two.db"]),
            ],
        );
        assert_stdout(&label, &outputs[0], "merged 0/2\nsave 1\n");
        assert_stdout(&label, &outputs[1], "merge 1\nmerged 2/2\nsave 1\n");
        let good = std::fs::read(directory.path().join("good.db")).expect("good.db");
        assert_eq!(assertion_counters(&good), one, "{label}");
        let two = std::fs::read(directory.path().join("two.db")).expect("two.db");
        assert_eq!(
            assertion_counters(&two),
            vec![[2, 2, 0, 0, 0, 0]; 2],
            "{label}"
        );
        // A functional-only database, from a model without assertion items.
        let (functional_run, _) = sim_cli::run_case_sequence(
            SUITE,
            "db_errors",
            optimized,
            &[],
            &[],
            &[(&[], &["+save=functional.db"])],
        );
        let functional =
            std::fs::read(functional_run.path().join("functional.db")).expect("functional.db");
        let mut flipped = good.clone();
        flipped[60] ^= 1;
        // The right hash and checksum, but an item table of one item.
        let mut short = 52u64.to_le_bytes().to_vec();
        short.extend_from_slice(&1u32.to_le_bytes());
        for count in [1u64, 1, 0, 0, 0, 0] {
            short.extend_from_slice(&count.to_le_bytes());
        }
        let short = database_with_payload(&good, &short);
        // (case, compile options, database, stdout, run-time error)
        type MergeCase<'a> = (&'a str, &'a [&'a str], Vec<u8>, &'a str, Option<String>);
        let cases: Vec<MergeCase> = vec![
            (
                "another design",
                &["-G", "N=3"],
                good.clone(),
                "merge -1\nmerged 0/3\nsave 1\n",
                Some(error(
                    "bad.db",
                    "it was saved by a model with different assertions",
                )),
            ),
            (
                "flipped bit",
                &[],
                flipped,
                "merge -1\nmerged 0/2\nsave 1\n",
                Some(error(
                    "bad.db",
                    "the checksum does not match (the file is corrupt)",
                )),
            ),
            (
                "short item table",
                &[],
                short,
                "merge -1\nmerged 0/2\nsave 1\n",
                Some(error(
                    "bad.db",
                    "the assertion section does not match its item table",
                )),
            ),
            (
                "no assertion section",
                &[],
                functional,
                "merge 0\nmerged 0/2\nsave 1\n",
                None,
            ),
        ];
        for (case, options, bytes, stdout, message) in cases {
            let label = format!("{label}, {case}");
            let (rerun, outputs) = sim_cli::run_case_sequence(
                SUITE,
                "merge_errors",
                optimized,
                &[],
                &[("bad.db", &bytes)],
                &[(options, &["+merge=bad.db", "+save=after.db"])],
            );
            let output = &outputs[0];
            assert_eq!(String::from_utf8_lossy(&output.stdout), stdout, "{label}");
            match message {
                Some(message) => {
                    assert_eq!(output.status.code(), Some(1), "{label}");
                    assert_eq!(llg_messages(output), [message], "{label}");
                }
                None => {
                    assert!(output.status.success(), "{label}");
                    assert!(llg_messages(output).is_empty(), "{label}");
                }
            }
            // The run's own counters only: nothing was merged.
            if options.is_empty() {
                let after = std::fs::read(rerun.path().join("after.db")).expect("after.db");
                assert_eq!(assertion_counters(&after), one, "{label}");
            }
        }
        // A database of another kind merges nothing (40.3.2.4 NOCOV); a
        // missing one is an error for every kind.
        let (_rerun, outputs) = sim_cli::run_case_sequence(
            SUITE,
            "merge_errors",
            optimized,
            &[],
            &[("good.db", &good)],
            &[
                (&[], &["+toggle=good.db"]),
                (&[], &["+merge=missing.db", "+toggle=missing.db"]),
            ],
        );
        assert_stdout(&label, &outputs[0], "toggle 0\nmerged 0/2\n");
        assert_eq!(outputs[1].status.code(), Some(1), "{label}");
        assert_eq!(
            String::from_utf8_lossy(&outputs[1].stdout),
            "merge -1\ntoggle -1\nmerged 0/2\n",
            "{label}"
        );
        let messages = llg_messages(&outputs[1]);
        assert_eq!(messages.len(), 2, "{label}: {messages:?}");
        for (message, site) in messages
            .iter()
            .zip(["merge_errors.sv:15:29", "merge_errors.sv:17:30"])
        {
            assert!(
                message.starts_with(&format!(
                    "ERROR: {site}: [SIM-010] (tb @ 0 ps) $coverage_merge: coverage database `missing.db` was not merged: "
                )),
                "{label}: {message}"
            );
        }
    }
}

#[test]
fn final_procedures_query_and_save_live_coverage() {
    let expected = include_str!("../fixtures/sim/feature_completion/sim_046/final_query.out");
    sim_cli::run_case_checked_matrix(SUITE, "final_query", &[], &|label, output| {
        assert_stdout(label, output, expected);
        assert!(llg_messages(output).is_empty(), "{label}");
    });
}

/// Assertion handles (39.3), their coverage properties and coverage
/// control through VPI (40.5) for an application loaded at run time.
#[test]
fn vpi_reads_and_controls_assertion_coverage() {
    let directory = super::sim_harness::TempDir::new("sim046-vpi").expect("temporary directory");
    let Some(library) = super::sim_040::plugin_library(SUITE, &directory, "vpi_coverage", &[])
    else {
        return;
    };
    sim_cli::run_case_backend_parity(
        SUITE,
        "vpi_coverage",
        include_str!("../fixtures/sim/feature_completion/sim_046/vpi_coverage.out"),
        &["--define-system-task", "task $vpi_cov(input int phase)"],
        &[("LLG_VPI_PLUGIN", &library)],
    );
}

/// A19-D46 with shared bodies: the five `leaf` instances run one shared
/// `always` body that counts in the model-wide counter array from its
/// instance record's base. Coverage started, stopped and reset per instance
/// through `vpi_control` after time 0 counts each instance's own
/// statements only, from its START on.
#[test]
fn vpi_started_statement_coverage_counts_per_shared_instance() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sim/feature_completion/sim_046/vpi_shared_start.sv");
    let compiled = llg::core::compile::compile_checked(&llg::core::compile::CompileOpts {
        files: vec![path.to_string_lossy().into_owned()],
        top: Some("tb".to_owned()),
        system_subroutines: vec!["task $cov_phase(input int phase)".to_owned()],
        ..Default::default()
    })
    .expect("vpi_shared_start compiles");
    let db = llg::core::db::Db::from_slang(&compiled.snapshot).expect("owned database");
    let c = llg::sim::codegen::generate_from_db_with_codegen_options(
        &db,
        &llg::sim::codegen::CodegenOptions {
            vpi: true,
            ..Default::default()
        },
    )
    .expect("vpi_shared_start emits")
    .model_c;
    assert!(
        c.contains("++llg_scov[I->"),
        "the shared body counts from its instance base"
    );
    let directory =
        super::sim_harness::TempDir::new("sim046-vpi-shared").expect("temporary directory");
    let Some(library) = super::sim_040::plugin_library(SUITE, &directory, "vpi_shared_start", &[])
    else {
        return;
    };
    sim_cli::run_case_backend_parity(
        SUITE,
        "vpi_shared_start",
        include_str!("../fixtures/sim/feature_completion/sim_046/vpi_shared_start.out"),
        &[
            "--vpi",
            "--define-system-task",
            "task $cov_phase(input int phase)",
        ],
        &[("LLG_VPI_PLUGIN", &library)],
    );
}

/// The generated C of `option_kinds.sv` (no `$coverage_*` call) without
/// the VPI catalog, with the code coverage kinds `kinds` requested.
fn option_kinds_model(kinds: llg::sim::codegen::CodeCoverageKinds) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sim/feature_completion/sim_046/option_kinds.sv");
    let compiled = llg::core::compile::compile_checked(&llg::core::compile::CompileOpts {
        files: vec![path.to_string_lossy().into_owned()],
        top: Some("tb".to_owned()),
        system_subroutines: vec!["task $cov_report()".to_owned()],
        ..Default::default()
    })
    .expect("option_kinds compiles");
    let db = llg::core::db::Db::from_slang(&compiled.snapshot).expect("owned database");
    llg::sim::codegen::generate_from_db_with_codegen_options(
        &db,
        &llg::sim::codegen::CodegenOptions {
            code_coverage: kinds,
            ..Default::default()
        },
    )
    .expect("option_kinds emits")
    .model_c
}

/// S46-D13, `--code-coverage`: without a `$coverage_*` call or the VPI
/// catalog a model carries no code coverage; the option compiles in the
/// kinds it names, started at time 0 (the last argument of the startup
/// call), and no other kind.
#[test]
fn code_coverage_option_compiles_in_and_starts_the_named_kinds() {
    use llg::sim::codegen::CodeCoverageKinds;
    let plain = option_kinds_model(CodeCoverageKinds::default());
    assert!(!plain.contains("llg_scov_model(") && !plain.contains("llg_tcov_model("));
    let both = option_kinds_model(CodeCoverageKinds::ALL);
    assert!(both.contains("llg_scov_model(llg_scov, 15u, &llg_scov_pack, 1);"));
    assert!(both.contains("llg_tcov_model(llg_model_tcov_signals, 3u, 1);"));
    let toggle = option_kinds_model(CodeCoverageKinds {
        statement: false,
        toggle: true,
    });
    assert!(!toggle.contains("llg_scov_model("));
    assert!(toggle.contains("llg_tcov_model(llg_model_tcov_signals, 3u, 1);"));
}

/// `--code-coverage` in a model built for VPI: the named kinds collect from
/// time 0 without a `$coverage_*` call and the others stay stopped
/// (A19-D46); `simulator.code_coverage` in the `--config` file does the
/// same (readme.md).
#[test]
fn code_coverage_option_collects_from_time_zero() {
    let directory =
        super::sim_harness::TempDir::new("sim046-option-kinds").expect("temporary directory");
    let Some(library) = super::sim_040::plugin_library(SUITE, &directory, "option_kinds", &[])
    else {
        return;
    };
    let vpi = ["--vpi", "--define-system-task", "task $cov_report()"];
    for (option, expected) in [
        (
            "--code-coverage",
            include_str!("../fixtures/sim/feature_completion/sim_046/option_kinds.out"),
        ),
        (
            "--code-coverage=toggle",
            include_str!("../fixtures/sim/feature_completion/sim_046/option_kinds_toggle.out"),
        ),
    ] {
        let args = [&vpi[..], &[option]].concat();
        sim_cli::run_case_backend_parity(
            SUITE,
            "option_kinds",
            expected,
            &args,
            &[("LLG_VPI_PLUGIN", &library)],
        );
    }
    let args = [&vpi[..], &["--config", "llg.toml"]].concat();
    sim_cli::run_case_backend_parity_with_files(
        SUITE,
        "option_kinds",
        include_str!("../fixtures/sim/feature_completion/sim_046/option_kinds_statement.out"),
        &args,
        &[("LLG_VPI_PLUGIN", &library)],
        &[(
            "llg.toml",
            "schema_version = 1\n[simulator]\ncode_coverage = [\"statement\"]\n",
        )],
    );
}

/// S46-D13: the statement counters leave the code they count unchanged: a
/// unique-if ladder reports both true conditions, a disabled named block
/// forming a whole fork branch ends it KILLED, the helper that a continuous
/// assignment and a `$strobe` call keeps its loops and locals, and the
/// process of an automatic variable without other effects is, apart from
/// its counters, the C of the same design without statement coverage: its
/// variable stays a frame cell.
#[test]
fn statement_counters_keep_the_shape_of_the_counted_code() {
    let expected = include_str!("../fixtures/sim/feature_completion/sim_046/statement_shapes.out");
    sim_cli::run_case_checked_matrix(SUITE, "statement_shapes", &[], &|label, output| {
        assert_stdout(label, output, expected);
        let messages = llg_messages(output);
        assert_eq!(messages.len(), 1, "{label}: {messages:?}");
        assert!(
            messages[0] == "WARNING: statement_shapes.sv:25:5: [SIM-011] unique violation: multiple matching items",
            "{label}: {messages:?}"
        );
    });
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sim/feature_completion/sim_046/statement_shapes.sv");
    let counted = std::fs::read_to_string(&path).expect("statement_shapes source");
    // The design without its coverage query names no statement coverage.
    let query = "    $display(\"statements %0d/%0d\", $coverage_get(`SV_COV_STATEMENT, `SV_COV_MODULE, tb),\n             $coverage_get_max(`SV_COV_STATEMENT, `SV_COV_MODULE, tb));\n";
    assert!(
        counted.contains(query),
        "the coverage query of statement_shapes.sv"
    );
    let uncounted = counted.replace(query, "");
    let render = |source: &str, options: &llg::sim::opt::OptConfig| {
        let compiled = llg::core::compile::compile_sources_checked(
            &[llg::core::compile::OwnedSource::compilation_unit(
                "statement_shapes.sv",
                source,
            )],
            &llg::core::compile::CompileOpts {
                top: Some("tb".to_owned()),
                ..Default::default()
            },
        )
        .expect("statement_shapes compiles");
        let db = llg::core::db::Db::from_slang(&compiled.snapshot).expect("owned database");
        llg::sim::codegen::generate_from_db_with_opts(&db, options)
            .expect("statement_shapes emits")
            .model_c
    };
    for options in [
        llg::sim::opt::OptConfig::default(),
        llg::sim::opt::OptConfig::none(),
    ] {
        let c = render(&counted, &options);
        let plain = render(&uncounted, &options);
        assert!(c.contains("++llg_scov["), "the model counts statements");
        assert!(!plain.contains("++llg_scov["), "{plain}");
        let counted_process: Vec<&str> = process_printing(&c, "\"right %0d\"")
            .into_iter()
            .filter(|line| !line.contains("++llg_scov["))
            .collect();
        assert_eq!(
            counted_process,
            process_printing(&plain, "\"right %0d\""),
            "{c}"
        );
        // `right` is read from the frame after the delay.
        let resumed = counted_process
            .iter()
            .position(|line| line.contains("LLG_CO_AWAIT("))
            .expect("the delay suspends");
        assert!(
            counted_process[resumed..]
                .iter()
                .any(|line| line.contains("LLG_NV_A(&F->")),
            "`right` is a frame cell: {c}"
        );
    }
}

/// The lines of the C function in `c` that contains `text`, from its
/// signature to its closing brace.
fn process_printing<'c>(c: &'c str, text: &str) -> Vec<&'c str> {
    let lines: Vec<&str> = c.lines().collect();
    let at = lines
        .iter()
        .position(|line| line.contains(text))
        .expect("the printing statement");
    let start = (0..at)
        .rev()
        .find(|&k| lines[k].starts_with("static ") && lines[k].ends_with('{'))
        .expect("the function signature");
    let end = (at..lines.len())
        .find(|&k| lines[k] == "}")
        .expect("the closing brace");
    lines[start..=end].to_vec()
}

/// The body of database section `bit` (8 statement, 16 toggle) after its
/// schema hash, in a file that holds only that section.
fn code_section(bytes: &[u8], bit: usize) -> &[u8] {
    assert_eq!(&bytes[..8], b"LLGCOVDB");
    assert_eq!(u32_at(bytes, 12), bit, "only that section");
    let length = u64_at(bytes, 40) as usize;
    &bytes[56..48 + length]
}

/// Statement counts of a statement section, in entity order.
fn statement_counts(bytes: &[u8]) -> Vec<u64> {
    let body = code_section(bytes, 8);
    let entities = u32_at(body, 0);
    assert_eq!(body.len(), 4 + entities * 8, "section length");
    (0..entities).map(|i| u64_at(body, 4 + i * 8)).collect()
}

/// Per bit of every signal of a toggle section: (sightings, 0->1, 1->0).
fn toggle_bits(bytes: &[u8]) -> Vec<(u8, u64, u64)> {
    let body = code_section(bytes, 16);
    let mut bits = Vec::new();
    let mut at = 4;
    for _ in 0..u32_at(body, 0) {
        let width = u32_at(body, at);
        at += 4;
        for _ in 0..width {
            bits.push((body[at], u64_at(body, at + 1), u64_at(body, at + 9)));
            at += 17;
        }
    }
    assert_eq!(at, body.len(), "section length");
    bits
}

/// S46-D13, S46-D14: statement and toggle sections save and merge across
/// runs; a toggle section of a model with other signals is refused while
/// the statement section still merges (readme.md).
#[test]
fn statement_and_toggle_sections_save_and_merge_across_runs() {
    let expected = include_str!("../fixtures/sim/feature_completion/sim_046/code_database.out");
    for optimized in [false, true] {
        let label = format!("{SUITE}/code_database, optimized={optimized}");
        let (directory, outputs) = sim_cli::run_case_sequence(
            SUITE,
            "code_database",
            optimized,
            &[],
            &[],
            &[
                (&[], &["+up"]),
                (&[], &["+tag=b", "+merge"]),
                (&["-G", "W=3"], &["+tag=c", "+merge"]),
            ],
        );
        let stdout: String = outputs
            .iter()
            .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
            .collect();
        assert_eq!(stdout, expected, "{label}");
        for output in &outputs[..2] {
            assert!(output.status.success(), "{label}");
            assert!(llg_messages(output).is_empty(), "{label}");
        }
        assert_eq!(outputs[2].status.code(), Some(1), "{label}");
        assert_eq!(
            llg_messages(&outputs[2]),
            ["ERROR: code_database.sv:17:16: [SIM-010] (tb @ 0 ps) $coverage_merge: coverage database `a.t.db` was not merged: it was saved by a model with different signals; no coverage changed"],
            "{label}"
        );
        let read = |name: &str| std::fs::read(directory.path().join(name)).expect(name);
        let first = statement_counts(&read("a.s.db"));
        assert_eq!(first.len(), 12, "{label}");
        assert_eq!(
            first.iter().filter(|count| **count == 1).count(),
            10,
            "{label}"
        );
        assert_eq!(first.iter().sum::<u64>(), 10, "{label}");
        let second = statement_counts(&read("b.s.db"));
        assert_eq!(
            second.iter().filter(|count| **count != 0).count(),
            11,
            "{label}"
        );
        assert_eq!(second.iter().sum::<u64>(), 20, "{label}");
        assert_eq!(toggle_bits(&read("a.t.db")), [(3, 1, 1); 2], "{label}");
        assert_eq!(toggle_bits(&read("b.t.db")), [(3, 1, 1); 2], "{label}");
        assert_eq!(toggle_bits(&read("c.t.db")), [(1, 0, 0); 3], "{label}");
    }
}

/// S46-D11 with statement and FSM sections: a section saved by a model with
/// other statements or other FSMs is not merged, `$coverage_merge` returns
/// SV_COV_ERROR and no count changes (readme.md).
#[test]
fn statement_and_fsm_sections_of_another_model_do_not_merge() {
    let expected = include_str!("../fixtures/sim/feature_completion/sim_046/merge_foreign.out");
    for optimized in [false, true] {
        let label = format!("{SUITE}/merge_foreign, optimized={optimized}");
        let (_directory, outputs) = sim_cli::run_case_sequence(
            SUITE,
            "merge_foreign",
            optimized,
            &[],
            &[],
            &[(&[], &[]), (&["-D", "MORE"], &["+merge"])],
        );
        let stdout: String = outputs
            .iter()
            .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
            .collect();
        assert_eq!(stdout, expected, "{label}");
        assert!(outputs[0].status.success(), "{label}");
        assert!(llg_messages(&outputs[0]).is_empty(), "{label}");
        assert_eq!(outputs[1].status.code(), Some(1), "{label}");
        assert_eq!(
            llg_messages(&outputs[1]),
            [
                "ERROR: merge_foreign.sv:26:33: [SIM-010] (tb @ 1 ns) $coverage_merge: coverage database `s.db` was not merged: it was saved by a model with different statements; no coverage changed",
                "ERROR: merge_foreign.sv:27:16: [SIM-010] (tb @ 1 ns) $coverage_merge: coverage database `f.db` was not merged: it was saved by a model with different FSMs; no coverage changed",
            ],
            "{label}"
        );
    }
}

/// S46-D14: toggle coverage counts the packed nets and variables of an
/// instance, its loop and conditional generate scopes and its ports, and no
/// array, real, string, event, block or package variable (readme.md).
#[test]
fn toggle_coverage_counts_instance_and_generate_scope_signals() {
    let expected = include_str!("../fixtures/sim/feature_completion/sim_046/toggle_scopes.out");
    sim_cli::run_case_checked_matrix(SUITE, "toggle_scopes", &[], &|label, output| {
        assert_stdout(label, output, expected);
        assert!(llg_messages(output).is_empty(), "{label}");
    });
}
