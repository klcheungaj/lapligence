//! simb-class-wide: wide values computed on their words, selected stores
//! into wide variables in place and wide writes published from pooled
//! snapshots keep every observation. The fixture readme says what each
//! source exercises and how its `.out` was checked.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_class_wide";

/// The flags of the surrounding run with `LLG_CO_DEBUG`, whose checks stop
/// the run when a value read by its words has another shape than its type.
fn debug_flags() -> String {
    match std::env::var("LLG_CFLAGS") {
        Ok(flags) if !flags.trim().is_empty() => format!("{flags} -DLLG_CO_DEBUG"),
        _ => "-DLLG_CO_DEBUG".to_owned(),
    }
}

/// Bitwise, arithmetic, shift, concatenation, conversion, comparison and
/// reduction operators at 65, 128, 129, 512 and 1024 bits, whole and
/// selected stores and a nonblocking register chain, with X and Z entering
/// and leaving, on every value lane.
#[test]
fn wide_operators_and_stores_keep_their_values() {
    let flags = debug_flags();
    sim_cli::run_case_backend_parity(
        SUITE,
        "wide_stores",
        include_str!("../fixtures/sim/feature_completion/ki_simb_class_wide/wide_stores.out"),
        &[],
        &[("LLG_CFLAGS", flags.as_str())],
    );
}

/// A forced wide variable under whole and selected stores, a monitored one
/// taking selected stores, and ports reading slices of one wide bus.
#[test]
fn forced_monitored_and_sliced_wide_values_are_observed() {
    let flags = debug_flags();
    sim_cli::run_case_backend_parity(
        SUITE,
        "wide_observers",
        include_str!("../fixtures/sim/feature_completion/ki_simb_class_wide/wide_observers.out"),
        &[],
        &[("LLG_CFLAGS", flags.as_str())],
    );
}

/// Concatenation parts that are narrow operands extended to wide parts,
/// signed and unsigned, with X and Z entering and leaving.
#[test]
fn narrow_operands_extended_to_wide_concatenation_parts() {
    let flags = debug_flags();
    sim_cli::run_case_backend_parity(
        SUITE,
        "wide_concat_parts",
        include_str!("../fixtures/sim/feature_completion/ki_simb_class_wide/wide_concat_parts.out"),
        &[],
        &[("LLG_CFLAGS", flags.as_str())],
    );
}
