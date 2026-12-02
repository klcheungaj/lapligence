//! RTL-105: frontend admission of `inout uwire` formals and concatenated
//! uwire inout actuals; continuous assignments to variables through runtime
//! selects reject (decision SB-D2). Oracles are derived by hand from IEEE
//! 1800-2009 (fixture readme).

use super::sim_cli;

const SUITE: &str = "feature_completion/rtl_105";

#[test]
fn inout_uwire_formals_collapse_with_one_driver() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/rtl_105/uwire_inout_formal.out");
    sim_cli::run_case(SUITE, "uwire_inout_formal", expected, "", &[]);
    sim_cli::run_case_backend_parity(SUITE, "uwire_inout_formal", expected, &[], &[]);
    sim_cli::run_case_after_db_drop(SUITE, "uwire_inout_formal", expected);
}

#[test]
fn concatenated_uwire_inout_actuals_are_not_drivers() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/rtl_105/uwire_concat_inout.out");
    sim_cli::run_case(SUITE, "uwire_concat_inout", expected, "", &[]);
    sim_cli::run_case_backend_parity(SUITE, "uwire_concat_inout", expected, &[], &[]);
    sim_cli::run_case_after_db_drop(SUITE, "uwire_concat_inout", expected);
}

#[test]
fn neg_uwire_formals_and_concatenations_keep_one_driver() {
    const COLLAPSED: &str = "a collapsed uwire net has 2 drivers";
    sim_cli::reject_case(SUITE, "neg_uwire_formal_two_drivers", COLLAPSED);
    sim_cli::reject_case(SUITE, "neg_uwire_concat_drivers", COLLAPSED);
    sim_cli::reject_case(
        SUITE,
        "neg_uwire_formal_local_drivers",
        "'uwire' net 'p' cannot have multiple drivers",
    );
    sim_cli::reject_case(
        SUITE,
        "neg_uwire_formal_pass_switch",
        "'uwire' net 'p' cannot be connected to 'inout' port",
    );
}

#[test]
fn neg_runtime_selected_continuous_assignments() {
    const CONSTANT: &str =
        "reference to non-constant variable 'i' is not allowed in a constant expression";
    sim_cli::reject_case(SUITE, "neg_assign_runtime_select_net", CONSTANT);
    sim_cli::reject_case(SUITE, "neg_assign_runtime_select_gate", CONSTANT);
    // A variable target takes constant selects only (Table 10-1, decision
    // SB-D2), whatever other writers the variable has.
    const TABLE_10_1: &str = "a continuous assignment drives a variable only as a whole or \
                              through constant bit-selects and part-selects";
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_assign_runtime_select_procedural",
        "CODEGEN-002",
        Some("8:12"),
        TABLE_10_1,
    );
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_assign_runtime_select_row",
        "CODEGEN-002",
        Some("8:12"),
        TABLE_10_1,
    );
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_assign_runtime_select_two",
        "CODEGEN-002",
        Some("7:12"),
        TABLE_10_1,
    );
}
