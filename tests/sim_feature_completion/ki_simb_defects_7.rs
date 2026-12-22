//! Reduced cases of simb-defects-7, one group per item. The fixture readme
//! says what each exercises and quotes the clauses; every `.out` is the
//! output of an industry-standard simulator (`asserton_vpi.out` that of
//! `asserton_gated_clock.sv`, readme section 5).
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_defects_7";

fn finish(fixture: &str, at: &str, time: &str) -> String {
    format!("INFO: {fixture}.sv:{at}: [SIM-001] (tb @ {time}) $finish called\n")
}

/// Assignment patterns of queues and dynamic arrays whose elements are
/// queues of records build every level, also through pushes and keyed outer
/// levels.
#[test]
fn patterns_of_nested_record_queues() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_7/nested_record_patterns.out"
    );
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "nested_record_patterns",
            expected,
            &finish("nested_record_patterns", "38:9", "0 ps"),
            &[],
            args,
        );
    }
}
