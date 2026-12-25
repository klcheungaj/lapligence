//! SIM-017: mailbox aggregate messages, handle messages, selected and
//! automatic destinations, cancellation and re-entry. Oracles are derived by
//! hand in the fixture readme.
use super::sim_cli;

const SUITE: &str = "feature_completion/sim_017";

#[test]
fn record_messages_copy_values_and_share_handles() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "records",
        include_str!("../fixtures/sim/feature_completion/sim_017/records.out"),
        &[],
        &[],
    );
    sim_cli::run_case_after_db_drop(
        SUITE,
        "records",
        include_str!("../fixtures/sim/feature_completion/sim_017/records.out"),
    );
}

#[test]
fn queue_and_dynamic_array_messages_are_deep_copies() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "containers",
        include_str!("../fixtures/sim/feature_completion/sim_017/containers.out"),
        &[],
        &[],
    );
}

#[test]
fn unpacked_array_messages_from_patterns() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "array_patterns",
        include_str!("../fixtures/sim/feature_completion/sim_017/array_patterns.out"),
        &[],
        &[],
    );
}

#[test]
fn handle_messages_keep_object_identity() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "handles",
        include_str!("../fixtures/sim/feature_completion/sim_017/handles.out"),
        &[],
        &[],
    );
}

#[test]
fn try_variants_preserve_message_and_destination() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "try_variants",
        include_str!("../fixtures/sim/feature_completion/sim_017/try_variants.out"),
        &[],
        &[],
    );
}

#[test]
fn selected_destinations_freeze_selectors_at_the_call() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "selected",
        include_str!("../fixtures/sim/feature_completion/sim_017/selected.out"),
        &[],
        &[],
    );
}

#[test]
fn mailbox_handles_in_members_arrays_and_formals() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "members",
        include_str!("../fixtures/sim/feature_completion/sim_017/members.out"),
        &[],
        &[],
    );
}

#[test]
fn killed_receivers_and_senders_never_duplicate_messages() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "cancellation",
        include_str!("../fixtures/sim/feature_completion/sim_017/cancellation.out"),
        &[],
        &[],
    );
}

/// Decision AB-O3: the put that wakes a receiver completes its get, so a
/// receiver killed before it resumes keeps its message (see the readme).
#[test]
fn woken_receiver_kill_keeps_its_message() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "woken_kill",
        include_str!("../fixtures/sim/feature_completion/sim_017/woken_kill.out"),
        &[],
        &[],
    );
}

#[test]
fn woken_processes_reenter_the_mailbox() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "reentry",
        include_str!("../fixtures/sim/feature_completion/sim_017/reentry.out"),
        &[],
        &[],
    );
}

#[test]
fn adopted_mailbox_witnesses() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "mailbox_aggregate",
        include_str!("../fixtures/sim/feature_completion/sim_017/mailbox_aggregate.out"),
        &[],
        &[],
    );
    sim_cli::run_case_backend_parity(
        SUITE,
        "mailbox_auto_capture",
        include_str!("../fixtures/sim/feature_completion/sim_017/mailbox_auto_capture.out"),
        &[],
        &[],
    );
}

#[test]
fn blocking_get_type_mismatch_ends_the_simulation() {
    sim_cli::run_case_checked_matrix(SUITE, "neg_blocking_mismatch", &[], &|label, output| {
        assert_eq!(output.status.code(), Some(1), "{label}: {output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "before\n",
            "{label}"
        );
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("ERROR: [SIM-010] mailbox retrieval type mismatch\n"),
            "{label}: {output:?}"
        );
    });
}

/// The probed industry-standard output: loop conditions retrieve at every
/// test and skipped operands never retrieve.
#[test]
fn aggregate_try_methods_in_loop_conditions_and_skipped_operands() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "loop_conditions",
        include_str!("../fixtures/sim/feature_completion/sim_017/loop_conditions.out"),
        &[],
        &[],
    );
}

#[test]
fn associative_array_messages_are_explicit_rejections() {
    sim_cli::reject_case(
        SUITE,
        "neg_assoc_message",
        "neg_assoc_message.sv:12:11: [CODEGEN-001] mailbox message of type `int$[string]` in `tb` is not supported: the message is an associative array, which a message cannot hold (SV 15.4.3, SIM-017)",
    );
}

#[test]
fn whole_array_variable_messages_are_explicit_rejections() {
    sim_cli::reject_case(
        SUITE,
        "neg_array_variable",
        "neg_array_variable.sv:13:11: [CODEGEN-001] mailbox message of unpacked array type `int$[0:3]` in `tb` is supported only from an assignment pattern or into and out of record members; a whole array variable operand is not supported (SIM-017)",
    );
    sim_cli::reject_case(
        SUITE,
        "neg_array_variable_get",
        "neg_array_variable_get.sv:12:11: [CODEGEN-001] mailbox message of unpacked array type `int$[0:3]` in `tb` is supported only from an assignment pattern or into and out of record members; a whole array variable operand is not supported (SIM-017)",
    );
}

#[test]
fn record_try_get_in_a_case_expression_is_an_explicit_rejection() {
    sim_cli::reject_case(
        SUITE,
        "neg_case_expression",
        "neg_case_expression.sv:13:11: [CODEGEN-004] mailbox `try_get` with an aggregate or selected operand in `tb` is supported only as a statement, in an assignment, a system-task argument, an if condition or a loop condition or step (SIM-017)",
    );
}

#[test]
fn null_handles_of_built_in_classes_report_their_statement() {
    let expected = include_str!("../fixtures/sim/feature_completion/sim_017/null_handles.out");
    let cases = [
        ("23:10", "mailbox", "put"),
        ("13:5", "mailbox", "get"),
        ("25:10", "mailbox", "peek"),
        ("26:14", "mailbox", "num"),
        ("16:12", "mailbox", "num"),
        ("28:14", "mailbox", "try_put"),
        ("29:14", "mailbox", "try_get"),
        ("30:14", "mailbox", "try_peek"),
        ("31:10", "semaphore", "put"),
        ("32:10", "semaphore", "get"),
        ("33:15", "semaphore", "try_get"),
        ("34:11", "process", "process::kill"),
        ("35:11", "process", "process::suspend"),
        ("36:11", "process", "process::resume"),
        ("37:11", "process", "process::await"),
        ("38:15", "process", "process::status"),
        ("39:11", "event", "event wait"),
        ("40:11", "event", "event wait"),
        ("41:11", "event", "wait_order"),
        ("42:11", "event", "event wait"),
        ("43:11", "event", "event wait"),
        ("45:9", "event", "event wait"),
    ];
    for (case, (position, object, access)) in cases.into_iter().enumerate() {
        sim_cli::run_case_failing_at_runtime(
            SUITE,
            "null_handles",
            &[&format!("+case={case}")],
            expected,
            &format!("null_handles.sv:{position} null {object} handle access: {access}"),
        );
    }
}
