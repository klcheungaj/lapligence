//! Reduced cases of simb-desc-arrays-2: fixed arrays nested in values,
//! packed fixed arrays that are class properties and module or automatic
//! event arrays store their elements on use above the dense limit
//! (`LLG_DENSE_FIXED_ARRAY_CELLS`, `rt/container/value_cells.c`). The
//! fixture readme says what each source exercises and quotes the clauses;
//! the `small_*` and `large_*` outputs are the output of an
//! industry-standard simulator, the others follow from the clauses.
use super::sim_cli;
use super::sim_harness;
use std::time::Duration;

const SUITE: &str = "feature_completion/ki_simb_desc_arrays_2";

fn finish(fixture: &str, at: &str, time: u32) -> String {
    format!("INFO: {fixture}.sv:{at}: [SIM-001] (tb @ {time} ns) $finish called\n")
}

/// Record member arrays of container elements, of a class property and of
/// an automatic record, class property arrays and event arrays, dense and
/// stored on use, with and without the VPI catalog (which declares each
/// event of a static event array).
#[test]
fn nested_arrays_and_event_arrays_keep_every_consumer() {
    let stderr = |fixture| finish(fixture, "121:9", 4);
    sim_cli::run_case(
        SUITE,
        "small_nested",
        include_str!("../fixtures/sim/feature_completion/ki_simb_desc_arrays_2/small_nested.out"),
        &stderr("small_nested"),
        &[],
    );
    let large =
        include_str!("../fixtures/sim/feature_completion/ki_simb_desc_arrays_2/large_nested.out");
    let stderr = stderr("large_nested");
    sim_cli::run_case(SUITE, "large_nested", large, &stderr, &[]);
    sim_cli::run_case_with_args(SUITE, "large_nested", large, &stderr, &[], &["--vpi"]);
}

/// Fixed arrays that are queue, dynamic and associative elements, dense and
/// stored on use.
#[test]
fn fixed_array_container_elements_keep_every_consumer() {
    let stderr = |fixture| finish(fixture, "43:5", 0);
    sim_cli::run_case(
        SUITE,
        "small_elements",
        include_str!("../fixtures/sim/feature_completion/ki_simb_desc_arrays_2/small_elements.out"),
        &stderr("small_elements"),
        &[],
    );
    let large =
        include_str!("../fixtures/sim/feature_completion/ki_simb_desc_arrays_2/large_elements.out");
    let stderr = stderr("large_elements");
    sim_cli::run_case(SUITE, "large_elements", large, &stderr, &[]);
    sim_cli::run_case_with_args(SUITE, "large_elements", large, &stderr, &[], &["--vpi"]);
}

/// Every form with 2^28 elements per array and a few written: the model
/// stores only those, where storage allocated whole would need 10 GiB per
/// string array.
#[test]
fn nested_arrays_of_two_to_the_28_elements_store_only_written_cells() {
    sim_cli::run_case(
        SUITE,
        "huge_nested",
        include_str!("../fixtures/sim/feature_completion/ki_simb_desc_arrays_2/huge_nested.out"),
        &finish("huge_nested", "66:9", 1),
        &[],
    );
}

/// A VPI application sees each element of an event array above the dense
/// limit, stored on use, in a model generated for VPI and in one that keeps
/// the catalog for a user system task.
#[test]
fn vpi_sees_elements_of_large_event_arrays() {
    let directory =
        sim_harness::TempDir::new("simb-desc-arrays-2-vpi").expect("temporary directory");
    let vpi = super::sim_041::static_archive(SUITE, &directory, "vpi_events", &[]);
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_desc_arrays_2/vpi_events.out");
    let stderr = finish("vpi_events", "18:9", 1);
    let args = [
        "--define-system-task",
        "task $events()",
        "--dpi-lib",
        vpi.as_str(),
    ];
    sim_cli::run_case_with_args(SUITE, "vpi_events", expected, &stderr, &[], &args);
    let mut vpi_args = args.to_vec();
    vpi_args.push("--vpi");
    sim_cli::run_case_with_args(SUITE, "vpi_events", expected, &stderr, &[], &vpi_args);
}

/// Walks over cells that pending ranges cover read them without storing
/// them (`llg_fixed_array_peek_read`, `llg_fixed_array_cells_differ`):
/// `$writememh`, a row sum, a stream of a row with a `with` range, equality
/// and `reverse`.
#[test]
fn walks_over_range_cells_read_without_storing_them() {
    sim_cli::run_case(
        SUITE,
        "range_reads",
        include_str!("../fixtures/sim/feature_completion/ki_simb_desc_arrays_2/range_reads.out"),
        &finish("range_reads", "33:9", 0),
        &[],
    );
}

/// `reverse` of two uniform rows of 2^24 cells (`+walk`) under a 256 MiB
/// address-space limit: storing each cell it reads peaks at about 800 MiB,
/// reading the range values at 13 MiB, so the model only finishes if the
/// range cells stay unstored. The limit is Linux `RLIMIT_AS`; elsewhere the
/// walk runs without one.
#[test]
fn reversing_range_cells_stays_within_a_small_address_space() {
    const LIMIT_KIB: u32 = 256 << 10;
    let (directory, output) = sim_cli::run_case_keeping_dir(SUITE, "range_reads", true, &[], &[]);
    assert!(
        output.status.success(),
        "{}",
        sim_cli::observed_output(&output)
    );
    let model = directory.path().join(format!(
        "build/sim/tb/build/bin/sim{}",
        std::env::consts::EXE_SUFFIX
    ));
    let mut command = if cfg!(target_os = "linux") {
        let mut command = sim_harness::command_without_core_dumps("sh");
        command.args(["-c", &format!("ulimit -v {LIMIT_KIB} && exec \"$0\" +walk")]);
        command.arg(&model);
        command
    } else {
        let mut command = std::process::Command::new(&model);
        command.arg("+walk");
        command
    };
    command.current_dir(directory.path());
    let output = sim_harness::run_command(&mut command, Duration::from_secs(300))
        .unwrap_or_else(|error| panic!("+walk: {error}"));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("walk 2 3 50331648\n"),
        "{}",
        sim_cli::observed_output(&output)
    );
}
