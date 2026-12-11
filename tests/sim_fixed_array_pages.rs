//! Paged descriptor storage of large unpacked arrays: a $readmemh memory of
//! a million words, arrays of 2^24 cells with ten cells written, and arrays at
//! the boundary between one page table and two levels. Expected output and
//! clauses: `tests/fixtures/sim/fixed_array_pages/readme.md`.
use crate::sim_cli;

const SUITE: &str = "fixed_array_pages";

#[test]
fn million_word_readmemh_memory_reads_back_in_loops() {
    sim_cli::run_case(
        SUITE,
        "readmem_million",
        include_str!("fixtures/sim/fixed_array_pages/readmem_million.out"),
        "INFO: readmem_million.sv:26:9: [SIM-001] (tb @ 0 ns) $finish called\n",
        &[],
    );
}

#[test]
fn sparsely_written_huge_arrays_keep_defaults_and_cell_waiters() {
    sim_cli::run_case(
        SUITE,
        "sparse_huge",
        include_str!("fixtures/sim/fixed_array_pages/sparse_huge.out"),
        "INFO: sparse_huge.sv:33:12: [SIM-001] (tb @ 6 ns) $finish called\n",
        &[],
    );
}

#[test]
fn arrays_at_the_directory_boundary_copy_compare_and_sample() {
    sim_cli::run_case(
        SUITE,
        "directory_bound",
        include_str!("fixtures/sim/fixed_array_pages/directory_bound.out"),
        "INFO: directory_bound.sv:34:24: [SIM-001] (tb @ 40 ns) $finish called\n",
        &[],
    );
}
