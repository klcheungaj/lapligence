//! End-of-run report: a run with no future events ends normally when only permanent processes
//! (continuous assignments, gates, links, `always*`) still wait, and reports a deadlock when an
//! `initial`, a fork branch it started or a task it called can never finish. The expected outputs
//! follow IEEE 1800-2009 9.2 and 9.6.1; the fixtures in `tests/fixtures/sim/end_of_run/` quote
//! them.

use crate::sim_cli;

const SUITE: &str = "end_of_run";
const NORMAL_END: &str =
    "INFO: [SIM-022] simulation ended without $finish (no processes remain) at time 1000\n";
const NORMAL_END_5: &str =
    "INFO: [SIM-022] simulation ended without $finish (no processes remain) at time 5000\n";
const DEADLOCK_0: &str =
    "WARNING: [SIM-019] simulation deadlock at time 0 (waiters never woken, no future events)\nINFO: [SIM-000] 0 error(s), 1 warning(s)\n";
const DEADLOCK_1: &str =
    "WARNING: [SIM-019] simulation deadlock at time 1000 (waiters never woken, no future events)\nINFO: [SIM-000] 0 error(s), 1 warning(s)\n";

macro_rules! end_case {
    ($test:ident, $fixture:literal, $stderr:expr) => {
        #[test]
        fn $test() {
            sim_cli::run_case(
                SUITE,
                $fixture,
                include_str!(concat!("fixtures/sim/end_of_run/", $fixture, ".out")),
                $stderr,
                &[],
            );
        }
    };
}

end_case!(
    continuous_assignment_waiter_is_a_normal_end,
    "assign_end",
    NORMAL_END
);
end_case!(always_waiters_are_a_normal_end, "always_end", NORMAL_END);
end_case!(
    gate_and_switch_waiters_are_a_normal_end,
    "gate_end",
    NORMAL_END
);
end_case!(
    always_comb_and_ff_waiters_are_a_normal_end,
    "comb_end",
    NORMAL_END
);
end_case!(
    fork_of_a_permanent_process_is_a_normal_end,
    "forked_end",
    NORMAL_END
);
end_case!(
    woken_initial_leaves_a_normal_end,
    "event_wakes_end",
    NORMAL_END_5
);

end_case!(
    initial_blocked_on_event_is_a_deadlock,
    "initial_event_deadlock",
    DEADLOCK_1
);
end_case!(
    initial_blocked_on_wait_is_a_deadlock,
    "initial_wait_deadlock",
    DEADLOCK_0
);
end_case!(
    blocked_fork_child_at_join_is_a_deadlock,
    "fork_join_deadlock",
    DEADLOCK_0
);
end_case!(
    blocked_join_none_child_is_a_deadlock,
    "fork_none_deadlock",
    DEADLOCK_1
);
end_case!(
    task_called_from_initial_is_a_deadlock,
    "task_deadlock",
    DEADLOCK_0
);
end_case!(
    fork_in_task_of_initial_is_a_deadlock,
    "task_fork_deadlock",
    DEADLOCK_1
);
end_case!(
    program_initial_is_a_deadlock,
    "program_deadlock",
    DEADLOCK_0
);
