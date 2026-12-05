//! End-to-end simulator tests for $display/$write/$monitor/$strobe,
//! hierarchical reads, signed-%d formatting, and bare event controls (Slang
//! compile → codegen → CMake build → run, like tests/sim_counter.rs).
//!
//! Each test
//! runs with the CWD pointed at a fresh temp dir (serialized through a mutex).

use crate::sim_cli;
use crate::sim_harness;
use std::sync::Mutex;

static CWD_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn sim_console_display_base_variants() {
    sim_cli::run_case(
        "monitor",
        "display_base_variants",
        "00101010\n052\n2a\n001010100522a         -3\n1x0z\nX\n3c\n074\n00111100\n00111100\n00010101\n025\n15\n",
        "",
        &[],
    );
}

fn assert_stdout(tag: &str, sv: &str, expected: &str) {
    let _guard = CWD_LOCK.lock().unwrap();
    let stdout = sim_harness::run_sim(sv, "tb", tag).expect("simulation should run");
    assert_eq!(stdout, expected);
}

#[test]
fn sim_monitor_registration_is_postponed() {
    sim_cli::run_case(
        "monitor",
        "monitor_registration_postponed",
        "CHECK: q=2\n",
        "",
        &[],
    );
}

#[test]
fn sim_monitor_time_alone_does_not_trigger() {
    sim_cli::run_case(
        "monitor",
        "monitor_time_alone_no_trigger",
        "CHECK: time=0 q=7\n",
        "",
        &[],
    );
}

#[test]
fn sim_monitor_replacement_coalesces_same_slot_changes() {
    sim_cli::run_case(
        "monitor",
        "monitor_replacement_coalesced",
        "NEW: q=3\n",
        "",
        &[],
    );
}

#[test]
fn sim_monitor_off_on_coalesces_same_slot_changes() {
    sim_cli::run_case(
        "monitor",
        "monitor_off_on_coalesced",
        "CHECK: q=0\nCHECK: q=4\n",
        "",
        &[],
    );
}

#[test]
fn sim_monitor_reenable_forces_equal_values() {
    sim_cli::run_case(
        "monitor",
        "monitor_reenable_forces_equal",
        "CHECK: q=9\nCHECK: q=9\n",
        "",
        &[],
    );
}

/// (a) `$monitor` of a counter: the t=0 registration prints the settled value, then the
/// monitor prints only when the displayed value changes, so each new count appears once.
#[test]
fn sim_monitor_change_detection() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let sv = r#"module tb;
    reg clk;
    reg [3:0] count;
    always @(posedge clk) count <= count + 1;
    always #5 clk = ~clk;
    initial begin
        clk = 0;
        count = 0;
        $monitor("count=%0d", count);
        #30 $finish;
    end
endmodule
"#;
    assert_stdout("mon", sv, "count=0\ncount=1\ncount=2\ncount=3\n");
}

/// (b) `$monitoroff` suspends printing and keeps the snapshot; `$monitoron` prints again
/// because the value changed while suspended (count=2 at t=20).
#[test]
fn sim_monitor_off_on() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let sv = r#"module tb;
    reg clk;
    reg [3:0] count;
    always @(posedge clk) count <= count + 1;
    always #5 clk = ~clk;
    initial begin
        clk = 0;
        count = 0;
        $monitor("count=%0d", count);
        #10 $monitoroff;
        #10 $monitoron;
        #20 $finish;
    end
endmodule
"#;
    assert_stdout(
        "monoff",
        sv,
        "count=0\ncount=1\ncount=2\ncount=3\ncount=4\n",
    );
}

/// (c) `$strobe` prints at the END of the time step (post-NBA), while a plain `$display`
/// at the same time sees the PRE-NBA value; the posedge at t=5 makes the difference visible.
#[test]
fn sim_strobe_sees_nba() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let sv = r#"module tb;
    reg clk;
    reg [3:0] count;
    always @(posedge clk) count <= count + 1;
    always #5 clk = ~clk;
    initial begin
        clk = 0;
        count = 0;
        #5 begin
            $display("disp=%0d", count);
            $strobe("stro=%0d", count);
        end
        #5 $finish;
    end
endmodule
"#;
    assert_stdout("stro", sv, "disp=0\nstro=1\n");
}

/// (d) A 3-part hierarchical READ (`u_mid.u_child.inner`) from the top. The child updates
/// `inner` on each posedge, and the read at t=34 follows the third posedge, so 3 is shown.
#[test]
fn sim_hierarchical_read() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let sv = r#"module child_mod(input logic clk);
    reg [3:0] inner;
    always @(posedge clk) inner <= inner + 1;
endmodule

module mid_mod(input logic clk);
    child_mod u_child(.clk(clk));
    initial u_child.inner = 4'd0;
endmodule

module tb;
    reg clk;
    mid_mod u_mid(.clk(clk));
    always #5 clk = ~clk;
    initial begin
        clk = 0;
        #34 $display("inner=%0d", u_mid.u_child.inner);
        #6 $finish;
    end
endmodule
"#;
    assert_stdout("hier", sv, "inner=3\n");
}

/// (e) Signed `%d`: the runtime honours `is_signed`, printing a signed value with its sign
/// bit set as negative (0xFF is -1, 0x80 is -128), and a negated unsized decimal literal too.
#[test]
fn sim_signed_display() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let sv = r#"module tb;
    reg signed [7:0] neg;
    initial begin
        neg = 8'hff;
        $display("neg=%0d", neg);
        neg = 8'h80;
        $display("min=%0d", neg);
        neg = 8'h7f;
        $display("pos=%0d", neg);
        $display("lit=%0d", -3);
        $finish;
    end
endmodule
"#;
    assert_stdout("signed", sv, "neg=-1\nmin=-128\npos=127\nlit=-3\n");
}

/// `$write` uses the same formatting as `$display` but does not append a
/// newline. Consecutive writes therefore remain on one line, and a following
/// display terminates that line exactly once.
#[test]
fn sim_write_does_not_append_newline() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let sv = r#"module tb;
    reg [7:0] value;
    initial begin
        value = 8'h2a;
        $write("value=%0d", value);
        $write(" hex=%0h", value);
        $display(" done");
        $write("tail");
        $finish;
    end
endmodule
"#;
    assert_stdout("write", sv, "value=42 hex=2a done\ntail");
}

/// (f) A bare event control (`always @(posedge clk);`, a statement with only the wait) must
/// compile, and the process must wait without error; the t=25 display prints 25000 ticks.
#[test]
fn sim_bare_event_control() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let sv = r#"module tb;
    reg clk;
    always @(posedge clk);
    always #5 clk = ~clk;
    initial begin
        clk = 0;
        #25 $display("done at %0t", $time);
        $finish;
    end
endmodule
"#;
    assert_stdout("bare_ev", sv, "done at 25000\n");
}
