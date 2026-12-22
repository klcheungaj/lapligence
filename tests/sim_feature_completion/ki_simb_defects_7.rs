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

/// Increments, decrements and compound assignments of nested elements, as
/// statements and expressions; a missing key reads the default, with the
/// warning of a read of a nonexistent entry, and the write creates it.
#[test]
fn nested_elements_take_increments_and_compound_assignments() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_7/nested_element_updates.out"
    );
    let stderr = format!(
        "{}{}INFO: [SIM-000] 0 error(s), 5 warning(s), 1 info(s)\n",
        "WARNING: [SIM-012] associative-array read of a nonexistent entry returns the default\n"
            .repeat(5),
        finish("nested_element_updates", "99:9", "0 ps")
    );
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "nested_element_updates",
            expected,
            &stderr,
            &[],
            args,
        );
    }
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_7/prefix_increment_object_member.out"
    );
    sim_cli::run_case(SUITE, "prefix_increment_object_member", expected, "", &[]);
}

/// Byte reads and writes of string elements of resizable containers, of
/// fixed arrays of strings and of string member arrays.
#[test]
fn string_elements_take_byte_selects() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_7/string_element_bytes.out"
    );
    let stderr = format!(
        "WARNING: [SIM-012] associative-array read of a nonexistent entry returns the default\n\
         {}INFO: [SIM-000] 0 error(s), 1 warning(s), 1 info(s)\n",
        finish("string_element_bytes", "71:9", "0 ps")
    );
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(SUITE, "string_element_bytes", expected, &stderr, &[], args);
    }
}

/// Every mix of fixed, dynamic, queue and associative levels at depth 2 and
/// 3 that llg admits: reads, writes, selects and updates of an integral
/// element, and whole and byte accesses of a string element.
#[test]
fn level_mixes_read_write_and_select() {
    let integral =
        include_str!("../fixtures/sim/feature_completion/ki_simb_defects_7/level_mixes.out");
    let strings =
        include_str!("../fixtures/sim/feature_completion/ki_simb_defects_7/level_mix_strings.out");
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "level_mixes",
            integral,
            &finish("level_mixes", "2114:5", "0 ps"),
            &[],
            args,
        );
        sim_cli::run_case_with_args(
            SUITE,
            "level_mix_strings",
            strings,
            &finish("level_mix_strings", "1401:5", "0 ps"),
            &[],
            args,
        );
    }
}

/// Bit and part selects of an element of a multidimensional class property;
/// a staged alias the statement does not read (its C is checked by
/// `generated_c_frame_lint`).
#[test]
fn class_property_cells_and_unread_aliases() {
    let cells = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_7/class_property_cell_bits.out"
    );
    sim_cli::run_case(
        SUITE,
        "class_property_cell_bits",
        cells,
        &finish("class_property_cell_bits", "18:9", "0 ps"),
        &[],
    );
    let alias = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_7/staged_alias_unread.out"
    );
    sim_cli::run_case(
        SUITE,
        "staged_alias_unread",
        alias,
        &finish("staged_alias_unread", "13:9", "0 ps"),
        &[],
    );
}

/// `$asserton` after a tick of a gated clock evaluates the gate and lets
/// the tick begin an attempt, for compiled and generic evaluation and
/// sequence engines.
#[test]
fn asserton_after_a_gated_tick_checks_that_tick() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_7/asserton_gated_clock.out"
    );
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "asserton_gated_clock",
            expected,
            &finish("asserton_gated_clock", "41:9", "96 ns"),
            &[],
            args,
        );
    }
}

/// `vpi_control(vpiAssertionEnable)` after a tick acts as `$asserton`, on
/// gated and ungated clocks.
#[test]
fn vpi_enable_after_a_tick_checks_that_tick() {
    let directory = super::sim_harness::TempDir::new("sd7-vpi").expect("temporary directory");
    let Some(library) = super::sim_040::plugin_library(SUITE, &directory, "asserton_vpi", &[])
    else {
        return;
    };
    sim_cli::run_case_backend_parity(
        SUITE,
        "asserton_vpi",
        include_str!("../fixtures/sim/feature_completion/ki_simb_defects_7/asserton_vpi.out"),
        &["--define-system-task", "task $vpi_enable(input integer n)"],
        &[("LLG_VPI_PLUGIN", &library)],
    );
}
