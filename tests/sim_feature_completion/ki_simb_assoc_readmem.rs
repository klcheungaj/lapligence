//! Reduced cases of simb-assoc-readmem: associative arrays kept in a B+ tree
//! and `$readmem` read in blocks with each word built once. The fixture readme
//! quotes the clauses; every `.out` is the output of an industry-standard
//! simulator.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_assoc_readmem";

/// Inserts and deletes between the steps of first/next/last/prev traversals
/// of small and large associative arrays with int, longint, wide and string
/// keys; next and prev from deleted and absent keys and past both ends.
#[test]
fn assoc_traversal_edits() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_assoc_readmem/assoc_traversal_edits.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "assoc_traversal_edits", expected, &[], &[]);
}

/// `$readmemh`/`$readmemb` of words with `_`, X/Z digits, comments and `@`
/// addresses into a selected range of four-state, two-state and 100-bit
/// memories, and a load of more than 64 KiB.
#[test]
fn readmem_digits_comments() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_assoc_readmem/readmem_digits_comments.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "readmem_digits_comments", expected, &[], &[]);
}
