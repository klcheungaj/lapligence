//! Reduced cases of simb-big-arrays-3: records of the column form as queue,
//! dynamic and associative elements whose member arrays have more than
//! 4,096 cells (`LLG_DENSE_FIXED_ARRAY_CELLS`), and named event arrays that
//! the VPI catalog describes once, their elements made on request. The
//! fixture readme says what each source exercises and quotes the clauses;
//! it names the source of each expected output.
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use super::{sim_cli, sim_harness};

const SUITE: &str = "feature_completion/ki_simb_big_arrays_3";

fn finish(fixture: &str, at: &str, time: u32) -> String {
    format!("INFO: {fixture}.sv:{at}: [SIM-001] (tb @ {time} ns) $finish called\n")
}

/// Bytes of generated C (model.c and the files it is split into) of
/// `fixture` generated with `args`.
fn generated_c_size(fixture: &str, args: &[&str]) -> u64 {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
        "tests/fixtures/sim/feature_completion/ki_simb_big_arrays_3/{fixture}.sv"
    ));
    let directory = sim_harness::TempDir::new("simb-big-arrays-3-size").expect("scratch");
    let mut command = Command::new(env!("CARGO_BIN_EXE_llg"));
    command
        .arg(&source)
        .args(["--top", "tb", "--gen-only"])
        .args(args)
        .arg("--out-dir")
        .arg(directory.path());
    let output = sim_harness::run_command(&mut command, Duration::from_secs(120))
        .expect("generate the model");
    assert!(output.status.success(), "{output:?}");
    std::fs::read_dir(directory.path().join("sim/tb"))
        .expect("model directory")
        .map(|entry| entry.expect("model directory entry"))
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with("model") && name.ends_with(".c")
        })
        .map(|entry| entry.metadata().expect("model file").len())
        .sum()
}

/// Column-form records with member arrays of 5000 cells as container
/// elements, each member array one item stored on use, and the same source
/// with 20 cells, one leaf per cell: copies to and from module, static block
/// and automatic records, comparison, `%p`, locator, ordering and queue
/// methods, and copies of the containers.
#[test]
fn column_records_are_container_elements_at_any_member_size() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_big_arrays_3/column_elements.out");
    let stderr = finish("column_elements", "129:5", 0);
    sim_cli::run_case(SUITE, "column_elements", expected, &stderr, &[]);
    sim_cli::run_case_with_args(
        SUITE,
        "column_elements",
        expected,
        &stderr,
        &[],
        &["-G", "N=20"],
    );
    // At 4,096 cells a member array fits the dense limit, but one leaf per
    // cell would pass the leaf limit of a record: each moves as one.
    let size = generated_c_size("column_elements", &["-G", "N=4096"]);
    assert!(size < 1_000_000, "{size}");
}

/// Elements of a two-dimensional event array above the dense limit, kept on
/// use, are selected by one index per dimension in waits, triggers, `ref`
/// arguments, assignments and `.triggered`, in every lowering mode.
#[test]
fn multidimensional_event_arrays_select_elements_stored_on_use() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_big_arrays_3/event_grid.out");
    let stderr = finish("event_grid", "49:9", 7);
    for args in [&[][..], &["--no-opt"], &["--vpi"]] {
        sim_cli::run_case_with_args(SUITE, "event_grid", expected, &stderr, &[], args);
    }
}

/// A VPI application reaches elements of declared and stored-on-use event
/// arrays, one- and two-dimensional and in a named block, in a model
/// generated for VPI and in one whose user system task keeps the catalog.
#[test]
fn vpi_makes_event_array_elements_on_request() {
    let directory =
        sim_harness::TempDir::new("simb-big-arrays-3-vpi").expect("temporary directory");
    let vpi = super::sim_041::static_archive(SUITE, &directory, "vpi_event_elements", &[]);
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_big_arrays_3/vpi_event_elements.out"
    );
    let stderr = finish("vpi_event_elements", "38:9", 3);
    let args = [
        "--define-system-task",
        "task $elements()",
        "--dpi-lib",
        vpi.as_str(),
    ];
    sim_cli::run_case_with_args(SUITE, "vpi_event_elements", expected, &stderr, &[], &args);
    let mut vpi_args = args.to_vec();
    vpi_args.push("--vpi");
    sim_cli::run_case_with_args(
        SUITE,
        "vpi_event_elements",
        expected,
        &stderr,
        &[],
        &vpi_args,
    );
}

/// The model of a static event array that keeps the VPI catalog does not
/// grow with the array: about the same C at 4,097, 2^20 and 2^24 + 1
/// elements (one catalog row per element, as before, needed about 80 bytes
/// of C and 1.7 KiB of generator memory each and stopped above 2^24).
#[test]
fn vpi_event_array_models_do_not_grow_with_the_array() {
    sim_cli::run_case_with_args(
        SUITE,
        "vpi_event_scale",
        "woke e[4096]\n",
        &finish("vpi_event_scale", "16:12", 2),
        &[],
        &["--vpi"],
    );
    let sizes = ["4097", "1048576", "16777217"].map(|elements| {
        generated_c_size(
            "vpi_event_scale",
            &["--vpi", "-G", &format!("N={elements}")],
        )
    });
    assert!(sizes.iter().all(|size| *size < 100_000), "{sizes:?}");
    assert!(
        sizes.iter().all(|size| size.abs_diff(sizes[0]) < 256),
        "{sizes:?}"
    );
}
