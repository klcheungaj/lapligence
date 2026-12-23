//! Reduced cases of the container nesting and boundary forms of
//! simb-containers-boundary. The fixture readme says what each exercises and
//! quotes the clauses; every `.out` is the output of an industry-standard
//! simulator, for a fixture it rejects that of the equivalent form the readme
//! names.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_containers_boundary";

/// Queue, dynamic and associative `ref` formals named in `fork`-`join`
/// branches, also in a nested fork, a call and a wait.
#[test]
fn container_ref_formals_reach_fork_join_branches() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_containers_boundary/fork_ref_containers.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "fork_ref_containers", expected, &[], &[]);
}

