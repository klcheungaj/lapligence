//! simb-class-values: narrow values handed by their words to the stores
//! that take them, and narrow indices converted from their words, keep every
//! observation. The fixture readme says what each source exercises and how
//! its `.out` was checked.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_class_values";

/// Stores of every narrow class width (nonblocking, block and task locals,
/// combinational members, nets) with X and Z entering and leaving, signed
/// and two-state targets, on every value lane. The models are built with
/// `LLG_CO_DEBUG`, whose checks stop the run when a store would change a
/// variable's width or sign or a value read by its words has another shape
/// than its type.
#[test]
fn every_class_width_stores_its_words() {
    // Keep any sanitizer or debug flags of the surrounding run.
    let flags = match std::env::var("LLG_CFLAGS") {
        Ok(flags) if !flags.trim().is_empty() => format!("{flags} -DLLG_CO_DEBUG"),
        _ => "-DLLG_CO_DEBUG".to_owned(),
    };
    sim_cli::run_case_backend_parity(
        SUITE,
        "class_stores",
        include_str!("../fixtures/sim/feature_completion/ki_simb_class_values/class_stores.out"),
        &[],
        &[("LLG_CFLAGS", flags.as_str())],
    );
}

/// Reads through an invalid index of a queue, dynamic array or associative
/// array of queues return the element type's default with its width and
/// sign, so the variable that stores it keeps its type (built with
/// `LLG_CO_DEBUG`, which stops a store that would change it).
#[test]
fn nested_invalid_reads_keep_the_element_type() {
    let flags = match std::env::var("LLG_CFLAGS") {
        Ok(flags) if !flags.trim().is_empty() => format!("{flags} -DLLG_CO_DEBUG"),
        _ => "-DLLG_CO_DEBUG".to_owned(),
    };
    sim_cli::run_case_backend_parity(
        SUITE,
        "nested_invalid_defaults",
        include_str!(
            "../fixtures/sim/feature_completion/ki_simb_class_values/nested_invalid_defaults.out"
        ),
        &[],
        &[("LLG_CFLAGS", flags.as_str())],
    );
}

/// Loops with an int index into arrays of narrow cells, out-of-range and
/// unknown indices, and functions with narrow arguments called from one
/// body shared by three instances.
#[test]
fn int_indices_and_narrow_calls_in_a_shared_body() {
    sim_cli::run_case(
        SUITE,
        "class_index_calls",
        include_str!(
            "../fixtures/sim/feature_completion/ki_simb_class_values/class_index_calls.out"
        ),
        "INFO: class_index_calls.sv:71:9: [SIM-001] (tb @ 62 ns) $finish called\n",
        &[],
    );
}

/// Function locals stored while $strobe and $monitor evaluate their
/// arguments in the Postponed region, and process locals stored while an
/// assertion with an asynchronous abort is active.
#[test]
fn postponed_evaluations_and_async_aborts_keep_local_stores() {
    sim_cli::run_case(
        SUITE,
        "class_regions",
        include_str!("../fixtures/sim/feature_completion/ki_simb_class_values/class_regions.out"),
        "INFO: class_regions.sv:52:16: [SIM-001] (tb @ 100 ns) $finish called\n",
        &[],
    );
}
