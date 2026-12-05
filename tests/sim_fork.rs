//! End-to-end fork/join simulator tests: Slang compile → codegen → C
//! compile → run, asserting the exact stdout against hand-simulated traces.
//!
//! These tests temporarily change the process working directory, so the
//! tests run with the CWD pointed at a fresh temp dir (serialized through a
//! mutex, to avoid process-wide CWD races).

use std::sync::Mutex;

use crate::sim_harness;

static CWD_LOCK: Mutex<()> = Mutex::new(());

/// Compile `sv` (top module `top`), codegen, compile the model with the
/// runtime and run it; returns the captured stdout. Each call uses
/// its own temp dir and restores the CWD afterwards.
fn run_design(sv: &str, top: &str, dir_tag: &str) -> Result<String, String> {
    sim_harness::run_sim(sv, top, dir_tag)
}

/// `fork … join`: two branches (`#5` / `#10`) writing signals; the parent
/// joins and only then $displays.  The #5 branch's write + display must come
/// before the #10 branch's, and the parent's display after both.
const JOIN_SV: &str = r#"module tb;
    reg [7:0] a, b;
    initial begin
        fork
            begin #5 a = 8'd1; $display("branch a at t=%0t a=%0d", $time, a); end
            begin #10 b = 8'd2; $display("branch b at t=%0t b=%0d", $time, b); end
        join
        $display("parent after join at t=%0t a=%0d b=%0d", $time, a, b);
        $finish;
    end
endmodule
"#;

// The join resumes the parent only after both children complete, at t=10 (10000 ticks),
// so the parent's display shows both a=1 and b=2.

#[test]
fn fork_join_waits_for_all_children() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let stdout = run_design(JOIN_SV, "tb", "join").expect("simulation should run");
    assert_eq!(
        stdout,
        "branch a at t=5000 a=1\nbranch b at t=10000 b=2\nparent after join at t=10000 a=1 b=2\n"
    );
}

/// `join_any`: the parent resumes after the FIRST branch completes; a later
/// `wait fork;` blocks until both branches have written their signals.
const JOIN_ANY_SV: &str = r#"module tb;
    reg [7:0] a, b;
    initial begin
        fork
            begin #10 a = 8'd1; end
            begin #20 b = 8'd2; end
        join_any
        $display("first branch done at t=%0t a=%0d", $time, a);
        wait fork;
        $display("both branches done at t=%0t a=%0d b=%0d", $time, a, b);
        $finish;
    end
endmodule
"#;

// `join_any` resumes the parent at the first completion (t=10), and `wait fork` then
// waits for the remaining child, so the second display shows both a and b (t=20).

#[test]
fn fork_join_any_resumes_on_first_branch() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let stdout = run_design(JOIN_ANY_SV, "tb", "joinany").expect("simulation should run");
    assert_eq!(
        stdout,
        "first branch done at t=10000 a=1\nboth branches done at t=20000 a=1 b=2\n"
    );
}

/// `join_none` + `wait fork`: the parent continues immediately after forking,
/// then `wait fork;` blocks until both branches are done.
const JOIN_NONE_WAIT_SV: &str = r#"module tb;
    reg [7:0] a, b;
    initial begin
        fork
            begin #5 a = 8'd1; end
            begin #10 b = 8'd2; end
        join_none
        $display("after join_none at t=%0t", $time);
        wait fork;
        $display("after wait fork at t=%0t a=%0d b=%0d", $time, a, b);
        $finish;
    end
endmodule
"#;

// `join_none` returns at t=0 before either child runs, and `wait fork` resumes the parent
// only after both children finish at t=10.

#[test]
fn fork_join_none_then_wait_fork() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let stdout = run_design(JOIN_NONE_WAIT_SV, "tb", "joinnone").expect("simulation should run");
    assert_eq!(
        stdout,
        "after join_none at t=0\nafter wait fork at t=10000 a=1 b=2\n"
    );
}

/// `disable fork`: a branch records a non-blocking assignment and then waits
/// on a long delay; the parent kills it with `disable fork;` before the NBA
/// region. The recorded update commits (S09-D8); the branch's later statement
/// never runs.
const DISABLE_FORK_SV: &str = r#"module tb;
    reg [7:0] a;
    reg ev;
    initial begin
        fork
            begin
                a <= 8'd7;
                ev = 1;
                #10 a <= 8'd8;
            end
        join_none
        @(posedge ev);
        disable fork;
        $display("after disable at t=%0t a=%0d", $time, a);
        #1 $display("after the NBA region at t=%0t a=%0d", $time, a);
        #20 $display("later at t=%0t a=%0d", $time, a);
        $finish;
    end
endmodule
"#;

// The parent's `$display` runs before the child's NBA commits (a=x), and `disable fork`
// kills the child before its later statement, so `a` stays 7 afterwards.

#[test]
fn disable_fork_keeps_the_updates_of_killed_children() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let stdout = run_design(DISABLE_FORK_SV, "tb", "disable").expect("simulation should run");
    assert_eq!(
        stdout,
        "after disable at t=0 a=x\nafter the NBA region at t=1000 a=7\nlater at t=21000 a=7\n"
    );
}

/// A `fork … join` inside a `for` loop: three iterations, each forking a
/// single `#1` branch that increments `acc`; the join makes each iteration
/// wait for its branch before the next fork.
const FORK_IN_FOR_SV: &str = r#"module tb;
    integer i;
    reg [3:0] acc;
    initial begin
        acc = 0;
        for (i = 0; i < 3; i = i + 1) begin
            fork
                #1 acc = acc + 1;
            join
        end
        $display("acc=%0d at t=%0t", acc, $time);
        $finish;
    end
endmodule
"#;

// Each iteration forks one child that finishes after #1, so each join returns in its own
// time step and `acc` accumulates to 3 at t=3.

#[test]
fn fork_join_inside_for_loop() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let stdout = run_design(FORK_IN_FOR_SV, "tb", "for").expect("simulation should run");
    assert_eq!(stdout, "acc=3 at t=3000\n");
}

#[test]
fn fork_single_sequential_branch_preserves_order_and_delays() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let source = r#"module tb;
        integer value;
        initial begin
            value = 0;
            fork
                begin
                    #2 value = 1;
                    #3 value = value + 1;
                end
            join
            $display("value=%0d at t=%0t", value, $time);
            $finish;
        end
    endmodule"#;
    let stdout = run_design(source, "tb", "single_sequential")
        .expect("a sequential fork branch should remain one process");
    assert_eq!(stdout, "value=2 at t=5000\n");
}
