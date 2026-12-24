//! Undriven and driven net-array cells: hand-computed values on every value
//! backend and generated-code bounds that do not grow with the cell count.
use crate::sim_cli;

use llg::core::{compile, db::Db};
use llg::sim::{self, opt::OptConfig};
use std::time::{Duration, Instant};

const SUITE: &str = "net_interval";
/// Generated C for the large fixtures; the per-cell lowering produced
/// 140.5 MB (65,537 cells) and over 300 MB (200,000 cells).
const MODEL_C_CAP_BYTES: usize = 1 << 20;
/// Generated C per driven cell of an electrical (multi-driver) net array:
/// its group, views, contribution and publication rows. The per-cell
/// lowering emitted about 4 KB per cell (18.3 MB for 4,500 cells).
const ELECTRICAL_CELL_CAP_BYTES: usize = 640;
/// Codegen wall time per optimizer mode, generous for loaded debug hosts; the
/// per-cell lowering took 28 s at 65,537 cells and did not finish 200,000.
const CODEGEN_CAP: Duration = Duration::from_secs(20);

fn assert_bounded_codegen(fixture: &str) {
    assert_codegen_within(fixture, MODEL_C_CAP_BYTES);
}

fn assert_codegen_within(fixture: &str, cap_bytes: usize) {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sim")
        .join(SUITE)
        .join(format!("{fixture}.sv"));
    let compiled = compile::compile_checked(&compile::CompileOpts {
        files: vec![source.to_string_lossy().into_owned()],
        top: Some("tb".to_owned()),
        ..Default::default()
    })
    .expect("fixture compiles");
    let db = Db::from_slang(&compiled.snapshot).expect("owned database");
    for (variant, opts) in [("opt", OptConfig::default()), ("no-opt", OptConfig::none())] {
        let started = Instant::now();
        let model = sim::codegen::generate_from_db_with_opts(&db, &opts).expect("codegen");
        let elapsed = started.elapsed();
        assert!(
            model.model_c.len() <= cap_bytes,
            "{fixture}/{variant}: model.c has {} bytes",
            model.model_c.len()
        );
        assert!(
            elapsed <= CODEGEN_CAP,
            "{fixture}/{variant}: codegen took {elapsed:?}"
        );
    }
}

#[test]
fn undriven_cells_keep_net_type_values_on_every_backend() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "undriven_cells",
        "w=f 5 f f u=f\n\
         t=00 10 00\n\
         s=111 111 free=zzzz zzzz\n\
         v=Pu0 HiZ Pu1 Su1\n\
         w2=f\n\
         forced=1010 zzzz\n\
         released=zzzz\n",
        &[],
        &[],
    );
}

#[test]
fn whole_array_inout_of_65537_cells_is_bounded_and_exact() {
    assert_bounded_codegen("inout_65537");
    sim_cli::run_case_backend_parity(
        SUITE,
        "inout_65537",
        "3c zz zz zz 3c\nzz 5a 5a zz\n00111100 01011010\n",
        &[],
        &[],
    );
}

#[test]
fn udp_cell_in_200000_cell_array_is_bounded_and_exact() {
    assert_bounded_codegen("udp_200000");
    sim_cli::run_case_backend_parity(
        SUITE,
        "udp_200000",
        "zzzz1zzz zzzzzzzz zzzzzzzz\nzzzz0zzz zzzzzzzz\nzzzzxzzz\n",
        &[],
        &[],
    );
}

#[test]
fn per_cell_drivers_of_4500_cells_share_one_body_and_resolve() {
    assert_bounded_codegen("cell_drivers_4500");
    sim_cli::run_case_backend_parity(
        SUITE,
        "cell_drivers_4500",
        "498568 00 96 36 4c\nfc 18\n0x0011xx\n",
        &[],
        &[],
    );
}

#[test]
fn whole_array_drivers_store_cell_runs_and_keep_cell_events() {
    assert_bounded_codegen("whole_drivers");
    sim_cli::run_case_backend_parity(
        SUITE,
        "whole_drivers",
        "762712 -280740 98 e0 -1965\nff -1 14 1\n55 06 0c\n09\n",
        &[],
        &[],
    );
}

#[test]
fn driven_inout_cells_of_4500_cells_are_table_rows_and_resolve() {
    assert_codegen_within("inout_cells_4500", 4500 * ELECTRICAL_CELL_CAP_BYTES);
    sim_cli::run_case_backend_parity(
        SUITE,
        "inout_cells_4500",
        "zz 3c 3c HiZ\n573139 001xxxxx df St1\n23 23\n",
        &[],
        &[],
    );
}

#[test]
fn undriven_cell_rejects_procedural_assignment() {
    sim_cli::reject_case(
        SUITE,
        "procedural_cell",
        "cannot assign to a net within a procedural context",
    );
}
