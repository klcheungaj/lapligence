//! A continuous assignment of a module instance whose value is a read of
//! another storage (a copy) has no process and no storage when only the
//! instance's own processes read its target by value: they read the source
//! instead (decision T1-D20). Every `.out` here is the output of an
//! industry-standard simulator on the same source. The fixture readme says
//! what each source exercises.
use super::comb_members::{member_labels, render};
use super::sim_cli;
use llg::sim::codegen::CodegenOptions;

const SUITE: &str = "feature_completion/ki_simb_copy";

/// How many rows of the member table of the fixture `name` are labelled
/// `label`, without and with the VPI catalog (which keeps every copy).
fn members(name: &str, label: &str) -> (usize, usize) {
    let count = |options| {
        member_labels(&render(SUITE, name, options))
            .into_iter()
            .filter(|row| *row == label)
            .count()
    };
    (
        count(CodegenOptions::default()),
        count(CodegenOptions {
            vpi: true,
            ..CodegenOptions::default()
        }),
    )
}

/// The arguments each source runs with, in both optimizer modes: none, and
/// the VPI catalog, which keeps every copy.
const MODES: [&[&str]; 2] = [&[], &["--vpi"]];

/// Each lane's chain of five copies collapses into reads of its register:
/// only the lane's term assignment stays a member.
#[test]
fn a_chain_of_copies_reads_its_register() {
    assert_eq!(members("chain", "tb.u.gen_lane[2].assign"), (1, 6));
    for args in MODES {
        sim_cli::run_case_with_args(
            SUITE,
            "chain",
            include_str!("../fixtures/sim/feature_completion/ki_simb_copy/chain.out"),
            "INFO: chain.sv:47:5: [SIM-001] (tb @ 60 ns) $finish called\n",
            &[],
            args,
        );
    }
}

/// The cells of a net array read only at constant indices are read at
/// their registers; the cells of an array also read at a run-time index
/// keep their copies.
#[test]
fn constant_cells_of_a_net_array_are_read_at_their_source() {
    assert_eq!(members("cells", "tb.u.g[1].assign"), (1, 2));
    assert_eq!(members("cells", "tb.u.assign"), (0, 2));
    for args in MODES {
        sim_cli::run_case_with_args(
            SUITE,
            "cells",
            include_str!("../fixtures/sim/feature_completion/ki_simb_copy/cells.out"),
            "INFO: cells.sv:43:5: [SIM-001] (tb @ 60 ns) $finish called\n",
            &[],
            args,
        );
    }
}

/// Readers of bit ranges of forwarded cells wait on the cells' source: a
/// copy the testbench reads, whose sensitivity names part of a cell, and
/// `always @*`, `always_comb` and a chain of copies inside the instance. The
/// testbench's own cell copy goes; the inverting one and `slot` stay.
#[test]
fn readers_of_parts_of_cells_wait_on_their_source() {
    assert_eq!(members("cell_parts", "tb.assign"), (2, 3));
    for args in MODES {
        sim_cli::run_case_with_args(
            SUITE,
            "cell_parts",
            include_str!("../fixtures/sim/feature_completion/ki_simb_copy/cell_parts.out"),
            "INFO: cell_parts.sv:40:5: [SIM-001] (tb @ 4 ns) $finish called\n",
            &[],
            args,
        );
    }
}

/// A forced copy keeps its process; the copy of it reads it, and the copy
/// nothing forces reads its source.
#[test]
fn a_forced_copy_is_kept() {
    assert_eq!(members("forced", "tb.u.assign"), (1, 3));
    for args in MODES {
        sim_cli::run_case_with_args(
            SUITE,
            "forced",
            include_str!("../fixtures/sim/feature_completion/ki_simb_copy/forced.out"),
            "INFO: forced.sv:26:9: [SIM-001] (tb @ 92 ns) $finish called\n",
            &[],
            args,
        );
    }
}

/// `$monitor`, a hierarchical name, a function, an assertion, a sampled
/// value, `$strobe`, an edge and a level wait keep the copies they observe;
/// only the plain copy is forwarded.
#[test]
fn observed_copies_are_kept() {
    assert_eq!(members("observers", "tb.u.assign"), (8, 9));
    for args in MODES {
        sim_cli::run_case_with_args(
            SUITE,
            "observers",
            include_str!("../fixtures/sim/feature_completion/ki_simb_copy/observers.out"),
            "INFO: observers.sv:45:5: [SIM-001] (tb @ 72 ns) $finish called\n",
            &[],
            args,
        );
    }
}
