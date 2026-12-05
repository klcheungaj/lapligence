//! End-to-end simulator tests for hierarchical WRITES (3+ parts, e.g.
//! `tb.dut.sig = 8'h2a;` and `tb.dut.vec[3:0] = 4'hf;`): Slang compile →
//! codegen → CMake build → run, like tests/sim_counter.rs.
//!
//! Reads of N-part hierarchical paths already work; these tests exercise the
//! write side: whole-signal blocking/NBA writes from a parent scope into a
//! child's reg, part-select/bit-select/indexed-part-select writes, and the
//! wake-on-write behaviour of a child process watching the target signal.
//! SystemVerilog implicit named (`.name`) and wildcard (`.*`) port
//! connections are also pinned after Slang resolves them.
//!
//! These tests temporarily change the process working directory, so each test
//! runs with the CWD pointed at a fresh temp dir (serialized through a mutex).

use crate::sim_harness;

/// Run `sv` in a fresh temp dir (holding the CWD mutex) and assert the
/// exact stdout.
fn assert_stdout(tag: &str, sv: &str, expected: &str) {
    let stdout = sim_harness::run_sim(sv, "tb_top", tag).expect("simulation should run");
    assert_eq!(stdout, expected);
}

#[test]
fn sim_implicit_named_and_wildcard_port_connections() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let sv = r#"`timescale 1ns/1ns
module child(input logic a, input logic b, output logic y);
    assign y = a ^ b;
endmodule

module named_child(input logic left, input logic right, output logic result);
    assign result = left & right;
endmodule

module tb_top;
    logic a;
    logic b;
    wire y;
    logic left;
    logic right;
    wire result;

    child u_wildcard (.*);
    named_child u_named (.left, .right, .result);

    initial begin
        a = 1'b1;
        b = 1'b0;
        left = 1'b1;
        right = 1'b1;
        #1 $display("wild=%0b named=%0b", y, result);
        $finish;
    end
endmodule
"#;
    assert_stdout("implicit_ports", sv, "wild=1 named=1\n");
}

/// (a) A 3-part blocking write from the top into a child's reg. The child's
/// `always @(reg1)` wakes on each write, and its initial reads the value at t=3 and t=7.
#[test]
fn sim_hier_write_whole_blocking() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let sv = r#"`timescale 1ns/1ns
module dut;
    reg [7:0] reg1;
    always @(reg1) $display("watch reg1=%0h", reg1);
    initial begin
        #3 $display("read reg1=%0h", reg1);
        #4 $display("read reg1=%0h", reg1);
        $finish;
    end
endmodule

module tb;
    dut u_dut();
endmodule

module tb_top;
    tb u_tb();
    initial begin
        #2 u_tb.u_dut.reg1 = 8'h2a;
        #2 u_tb.u_dut.reg1 = 8'hff;
        #10 $finish;
    end
endmodule
"#;
    assert_stdout(
        "hier_whole",
        sv,
        "watch reg1=2a\nread reg1=2a\nwatch reg1=ff\nread reg1=ff\n",
    );
}

/// (b) Hierarchical part-select, descending part-select, bit-select and indexed part-select
/// writes on a child's regs; the child displays the final values (`vec=ab v2=28`) at t=9.
#[test]
fn sim_hier_write_selects() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let sv = r#"`timescale 1ns/1ns
module dut;
    reg [7:0] vec;
    reg [7:0] v2;
    initial begin
        vec = 8'h00;
        v2 = 8'h00;
        #9 $display("vec=%0h v2=%0h", vec, v2);
        $finish;
    end
endmodule

module tb;
    dut u_dut();
endmodule

module tb_top;
    tb u_tb();
    initial begin
        #2 u_tb.u_dut.vec[3:0] = 4'hf;
        #2 u_tb.u_dut.vec[7:4] = 4'ha;
        #2 u_tb.u_dut.vec[2] = 1'b0;
        #2 u_tb.u_dut.v2[3 +: 4] = 4'h5;
        #10 $finish;
    end
endmodule
"#;
    assert_stdout("hier_sel", sv, "vec=ab v2=28\n");
}

/// (c) A hierarchical NBA write with a clock: the child's `cnt` increments once per posedge
/// (hierarchical read on the RHS, hierarchical write on the LHS), so the t=24 display shows 2.
#[test]
fn sim_hier_write_nba_clock() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let sv = r#"`timescale 1ns/1ns
module dut;
    reg [3:0] cnt;
    initial cnt = 0;
endmodule

module tb;
    dut u_dut();
endmodule

module tb_top;
    reg clk;
    tb u_tb();
    always @(posedge clk) u_tb.u_dut.cnt <= u_tb.u_dut.cnt + 1;
    always #5 clk = ~clk;
    initial begin
        clk = 0;
        #24 $display("cnt=%0d", u_tb.u_dut.cnt);
        #10 $finish;
    end
endmodule
"#;
    assert_stdout("hier_nba", sv, "cnt=2\n");
}

/// (d) A hierarchical bit-select can use a runtime variable index.
#[test]
fn sim_hier_write_variable_index() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let sv = r#"`timescale 1ns/1ns
module dut;
    reg [7:0] vec;
    initial vec = 8'h00;
endmodule

module tb;
    dut u_dut();
endmodule

module tb_top;
    integer i;
    tb u_tb();
    initial begin
        i = 2;
        #1;
        u_tb.u_dut.vec[i] = 1'b1;
        #1 $display("vec=%h", u_tb.u_dut.vec);
        $finish;
    end
endmodule
"#;
    assert_stdout("hier_idx", sv, "vec=04\n");
}
