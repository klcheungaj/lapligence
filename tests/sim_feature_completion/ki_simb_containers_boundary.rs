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

/// Queues and dynamic arrays nested in container elements as `ref` and
/// `const ref` actuals of tasks and functions, with the element changed,
/// removed, moved and outdated through another name while a task holds it.
#[test]
fn nested_queues_and_dynamic_arrays_are_ref_actuals() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_containers_boundary/nested_ref_actuals.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "nested_ref_actuals", expected, &[], &[]);
}

/// Queue and dynamic-array members of record elements of resizable and fixed
/// arrays as `ref` and `const ref` actuals, also of a waiting task.
#[test]
fn record_element_members_are_ref_actuals() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_containers_boundary/record_member_refs.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "record_member_refs", expected, &[], &[]);
}

/// Container properties selected through computed handles in `wait`
/// conditions, evaluated again at each check and woken by what selects them.
#[test]
fn wait_conditions_evaluate_computed_handles_again() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_containers_boundary/wait_computed_handles.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "wait_computed_handles", expected, &[], &[]);
}

/// Container properties selected through computed handles in event controls,
/// evaluated with their handle when the control arms and after each wake.
#[test]
fn event_controls_evaluate_computed_handles_again() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_containers_boundary/event_computed_handles.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "event_computed_handles", expected, &[], &[]);
}

/// Queues and dynamic arrays a run-time index selects in a fixed array of a
/// container element or of a record member array.
#[test]
fn run_time_indices_select_containers_in_element_cells() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_containers_boundary/runtime_cell_members.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "runtime_cell_members", expected, &[], &[]);
}

/// The level mixes with a run-time index at a fixed level that holds a
/// queue or dynamic array, for packed and string elements.
#[test]
fn level_mixes_with_run_time_cells() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_containers_boundary/level_mixes_runtime_cells.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "level_mixes_runtime_cells", expected, &[], &[]);
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_containers_boundary/level_mix_runtime_cell_strings.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "level_mix_runtime_cell_strings", expected, &[], &[]);
}

/// `foreach` with queue, dynamic and associative levels below a string key.
#[test]
fn foreach_walks_dynamic_levels_below_a_string_key() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_containers_boundary/foreach_string_levels.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "foreach_string_levels", expected, &[], &[]);
}

/// `foreach` over arrays selected through calls, computed handles and
/// called selections evaluates them at each bound test and key step.
#[test]
fn foreach_evaluates_called_selections_at_each_step() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_containers_boundary/foreach_call_steps.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "foreach_call_steps", expected, &[], &[]);
}

/// `foreach` over an element that is a fixed array of queues or dynamic
/// arrays walks its fixed levels and the cells they select.
#[test]
fn foreach_walks_fixed_levels_of_an_element() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_containers_boundary/foreach_fixed_cells.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "foreach_fixed_cells", expected, &[], &[]);
}

/// `$strobe` and `$monitor` evaluate nested elements, record members and
/// computed handles where they print.
#[test]
fn deferred_reports_evaluate_nested_elements_where_they_print() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_containers_boundary/deferred_nested_reports.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "deferred_nested_reports", expected, &[], &[]);
}
