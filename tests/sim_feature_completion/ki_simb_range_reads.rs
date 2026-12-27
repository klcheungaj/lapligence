//! Reduced cases of simb-range-reads: generated-code reads of fixed-array
//! cells that a pending range covers (a row pattern, a `default:` pattern, a
//! row or array copy) borrow the range's value without storing the cell, and
//! the range holding a cell is found in logarithmic time
//! (`rt/scheduler/fixed_arrays.c`). The fixture readme says what each source
//! exercises and quotes the clauses; the outputs are those of an
//! industry-standard simulator, which the clauses and an independent
//! evaluation of the scale cases agree with.
use super::sim_cli;
use super::sim_harness;
use std::time::Duration;

const SUITE: &str = "feature_completion/ki_simb_range_reads";

fn finish(fixture: &str, at: &str, time: u32) -> String {
    format!("INFO: {fixture}.sv:{at}: [SIM-001] (tb @ {time} ns) $finish called\n")
}

/// Range cells of `int`, wide and 65-bit 4-state, 2-state, signed byte,
/// packed struct and enum arrays, read as operands, in `foreach` bodies,
/// through selects, `inside` and an event control; a write after such reads
/// changes only its cell, and a byte-reversing stream leaves an image range.
#[test]
fn range_cells_of_every_kind_read_their_range_values() {
    sim_cli::run_case(
        SUITE,
        "cell_kinds",
        include_str!("../fixtures/sim/feature_completion/ki_simb_range_reads/cell_kinds.out"),
        &finish("cell_kinds", "71:9", 4),
        &[],
    );
}

/// A right-to-left stream with a slice between signed descriptor arrays
/// keeps the target's signed cell type in its reordered default and cells
/// (defect found on the way: they read as unsigned).
#[test]
fn sliced_streams_keep_the_signed_cell_type() {
    sim_cli::run_case(
        SUITE,
        "stream_sign",
        include_str!("../fixtures/sim/feature_completion/ki_simb_range_reads/stream_sign.out"),
        &finish("stream_sign", "13:9", 0),
        &[],
    );
}

/// Checks the plain run of a built `range_scale` and returns its model path.
fn range_scale_model(
    directory: &sim_harness::TempDir,
    output: &std::process::Output,
) -> std::path::PathBuf {
    assert!(
        output.status.success()
            && String::from_utf8_lossy(&output.stdout)
                == include_str!(
                    "../fixtures/sim/feature_completion/ki_simb_range_reads/range_scale.out"
                ),
        "{}",
        sim_cli::observed_output(output)
    );
    directory.path().join(format!(
        "build/sim/tb/build/bin/sim{}",
        std::env::consts::EXE_SUFFIX
    ))
}

/// About 100,000 pending ranges (`+ranges`), most of them cut out of
/// larger ones, then a `foreach` sum and 100,000 element reads: a model run
/// takes well under a second, and the bound leaves a wide margin. Ranges
/// kept in a list (each read and each write walking all of them) need hours.
#[test]
fn a_hundred_thousand_ranges_stay_fast() {
    let (directory, output) = sim_cli::run_case_keeping_dir(SUITE, "range_scale", true, &[], &[]);
    let model = range_scale_model(&directory, &output);
    let mut command = std::process::Command::new(&model);
    command.arg("+ranges").current_dir(directory.path());
    let output = sim_harness::run_command(&mut command, Duration::from_secs(20))
        .unwrap_or_else(|error| panic!("+ranges: {error}"));
    assert!(
        output.status.success()
            && String::from_utf8_lossy(&output.stdout)
                == "sum -39588525898\nreads -2474282900\ncells -1 -503 7000 -99801 998\nsmall -402 0\n",
        "{}",
        sim_cli::observed_output(&output)
    );
}

/// A `foreach` sum and a loop of element reads over two uniform rows of
/// 2^24 cells (`+walk`) under a 256 MiB address-space limit: storing each
/// cell read peaks at about 800 MiB, reading the range values at 14 MiB, so
/// the model only finishes if the cells stay unstored. The limit is Linux
/// `RLIMIT_AS`; elsewhere the walk runs without one.
#[test]
fn reading_range_cells_stays_within_a_small_address_space() {
    const LIMIT_KIB: u32 = 256 << 10;
    let (directory, output) = sim_cli::run_case_keeping_dir(SUITE, "range_scale", true, &[], &[]);
    let model = range_scale_model(&directory, &output);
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
    assert!(
        output.status.success()
            && String::from_utf8_lossy(&output.stdout)
                == "walk sum 134217823\nwalk products 251658525\nsmall 6 5\n",
        "{}",
        sim_cli::observed_output(&output)
    );
}
