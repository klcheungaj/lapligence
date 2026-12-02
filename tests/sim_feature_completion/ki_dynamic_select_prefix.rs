//! KI dynamic select prefix: a constant select below a runtime selector
//! (`v[i][7:0]`, `m[1][j][3:0]`, `ps[i].lo[3:0]`) reads and writes the
//! longest static prefix that encloses the runtime selector (IEEE 1800-2009
//! 11.5.3), so its readers wake on every bit of that prefix (10.3.2,
//! 9.2.2.2.1, 9.4.2) and its writers cover the prefix's whole expansion
//! (6.5). The fixture readme derives the expected output and quotes the
//! clauses.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_dynamic_select_prefix";

#[test]
fn constant_selects_below_runtime_selectors_wake_on_the_whole_prefix() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_dynamic_select_prefix/dynamic_select_reads.out"
    );
    let finish = "INFO: dynamic_select_reads.sv:68:5: [SIM-001] (tb @ 9 ns) $finish called\n";
    sim_cli::run_case(SUITE, "dynamic_select_reads", expected, finish, &[]);
    sim_cli::run_case_with_args(
        SUITE,
        "dynamic_select_reads",
        expected,
        finish,
        &[],
        &["--vpi"],
    );
}

#[test]
fn instance_array_terminals_below_runtime_selectors_wake_on_the_whole_prefix() {
    sim_cli::run_case(
        SUITE,
        "instance_array_terminals",
        include_str!(
            "../fixtures/sim/feature_completion/ki_dynamic_select_prefix/instance_array_terminals.out"
        ),
        "INFO: instance_array_terminals.sv:36:5: [SIM-001] (tb @ 5 ns) $finish called\n",
        &[],
    );
}

#[test]
fn writers_of_a_runtime_select_cover_its_whole_prefix() {
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_continuous_select_writers",
        "CODEGEN-002",
        Some("16:10"),
        "multiple continuous assignments to variable storage `tb.cv (packed bits 28 +: 4)` (also \
         written by port `tb.d.y` at ",
    );
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_mixed_select_writers",
        "CODEGEN-002",
        Some("12:10"),
        "variable storage `tb.cv (packed bits 28 +: 4)` has both a continuous assignment and a \
         procedural assignment by `tb.always_comb`",
    );
}
