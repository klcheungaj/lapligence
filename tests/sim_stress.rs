//! End-to-end simulator stress tests: larger regression designs run through the
//! full Slang compile → codegen → CMake build → run pipeline, checked against
//! exact stdout.
//!
//! These tests change the process working directory, so each runs in a fresh temp
//! dir while holding a mutex that serializes CWD changes.

use std::sync::Mutex;

use crate::sim_harness;

static CWD_LOCK: Mutex<()> = Mutex::new(());

/// Compile `sv`, codegen the model, build the simulator executable and run it,
/// returning the exact stdout.  Fails the test on any compile/codegen/cmake/run
/// error.  The caller must hold `CWD_LOCK`; the CWD is moved to a fresh
/// temp dir and restored afterwards.
fn run_sim(name: &str, sv: &str) -> String {
    sim_harness::run_sim(sv, "tb", name).expect("simulation should run")
}

// ── 1. FIFO ───────────────────────────────────────────────────────────────────

/// A DEPTH=4 / DW=8 registered-read FIFO driven through fill, an overrun while
/// full, wrap-around, drain and an underrun while empty. The expected lines follow
/// from the posedge NBA schedule; the ignored overrun and underrun leave `rdata` unchanged.
#[test]
fn stress_fifo_push_pop() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let sv = r#"module fifo #(parameter DEPTH = 4, parameter DW = 8) (
    input  logic        clk,
    input  logic        rst_n,
    input  logic        push,
    input  logic        pop,
    input  logic [DW-1:0] wdata,
    output logic [DW-1:0] rdata,
    output logic        full,
    output logic        empty,
    output logic [1:0]  head,
    output logic [1:0]  tail
);
    reg [DW-1:0] mem [0:DEPTH-1];

    always @(posedge clk or negedge rst_n) begin
        if (!rst_n) begin
            head  <= 2'd0;
            tail  <= 2'd0;
            full  <= 1'b0;
            empty <= 1'b1;
            rdata <= 8'h00;
        end else begin
            if (push && !full) begin
                mem[head] <= wdata;
                head <= head + 2'd1;
            end
            if (pop && !empty) begin
                rdata <= mem[tail];
                tail <= tail + 2'd1;
            end
            if (push && !full) begin
                full  <= (head + 2'd1 == tail);
                empty <= 1'b0;
            end else if (pop && !empty) begin
                empty <= (tail + 2'd1 == head);
                full  <= 1'b0;
            end
        end
    end
endmodule

module tb;
    reg clk, rst_n, push, pop;
    reg [7:0] wdata;
    wire [7:0] rdata;
    wire full, empty;
    wire [1:0] head, tail;

    fifo #(.DEPTH(4), .DW(8)) u_fifo(
        .clk(clk), .rst_n(rst_n), .push(push), .pop(pop), .wdata(wdata),
        .rdata(rdata), .full(full), .empty(empty), .head(head), .tail(tail)
    );

    always #5 clk = ~clk;

    initial begin
        clk = 0; rst_n = 1; push = 0; pop = 0; wdata = 8'h00;
        #1 rst_n = 0;
        #3 rst_n = 1; push = 1; wdata = 8'h11;
        #10 push = 1; wdata = 8'h22;
        #10 push = 1; wdata = 8'h33;
        #10 push = 1; wdata = 8'h44;
        #10 push = 1; wdata = 8'hEE;
        #2 $display("push-when-full: full=%b empty=%b head=%0d tail=%0d rdata=%h", full, empty, head, tail, rdata);
        #8 push = 0; pop = 1;
        #10 pop = 1;
        #10 pop = 0; push = 1; wdata = 8'h55;
        #10 push = 0;
        #3 $display("full=%b empty=%b head=%0d tail=%0d rdata=%h", full, empty, head, tail, rdata);
        pop = 1;
        #7 pop = 1;
        #10 pop = 1;
        #10 pop = 1;
        #10 pop = 1;
        #2 $display("full=%b empty=%b head=%0d tail=%0d rdata=%h", full, empty, head, tail, rdata);
        #10 $display("pop-when-empty: empty=%b head=%0d tail=%0d rdata=%h", empty, head, tail, rdata);
        $finish;
    end
endmodule
"#;
    assert_eq!(
        run_sim("fifo", sv),
        "push-when-full: full=1 empty=0 head=0 tail=0 rdata=00\n\
         full=0 empty=0 head=1 tail=2 rdata=22\n\
         full=0 empty=1 head=1 tail=1 rdata=55\n\
         pop-when-empty: empty=1 head=1 tail=1 rdata=55\n"
    );
}

// ── 2. CPU-lite datapath ─────────────────────────────────────────────────────

/// A 4-bit ALU, a 2-entry register file and a reset FSM that run a short program
/// through all four ALU ops; `ra`/`rb` show the register reads one cycle late.
/// `alu_y` and `eq` read X until the first operand latch commits, because
/// `alu_a`/`alu_b`/`alu_op` start X; later values follow from the FSM schedule.
#[test]
fn stress_cpu_lite_datapath() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let sv = r#"module alu (
    input  logic [1:0] op,
    input  logic [3:0] a,
    input  logic [3:0] b,
    output logic [3:0] y,
    output logic eq
);
    always_comb begin
        eq = (a == b);
        case (op)
            2'd0: y = a + b;
            2'd1: y = a - b;
            2'd2: y = a & b;
            default: y = a | b;
        endcase
    end
endmodule

module cpu_lite (
    input  logic clk, rst_n, start,
    output logic [3:0] ra, rb,
    output logic [3:0] alu_y,
    output logic eq,
    output logic done
);
    reg [3:0] state;
    reg [3:0] regfile [0:1];
    reg [3:0] alu_a, alu_b;
    reg [1:0] alu_op;
    wire [3:0] y;
    wire eq_w;

    alu u_alu(.op(alu_op), .a(alu_a), .b(alu_b), .y(y), .eq(eq_w));
    assign alu_y = y;
    assign eq = eq_w;

    always @(posedge clk or negedge rst_n) begin
        if (!rst_n) begin
            state <= 4'd0;
            regfile[0] <= 4'd0;
            regfile[1] <= 4'd0;
            ra <= 4'd0;
            rb <= 4'd0;
            done <= 1'b0;
        end else begin
            ra <= regfile[0];
            rb <= regfile[1];
            case (state)
                4'd0: if (start) state <= 4'd1;
                4'd1: begin regfile[0] <= 4'd3; state <= 4'd2; end
                4'd2: begin regfile[1] <= 4'd5; state <= 4'd3; end
                4'd3: begin alu_a <= regfile[0]; alu_b <= regfile[1]; alu_op <= 2'd0; state <= 4'd4; end
                4'd4: begin regfile[0] <= y; state <= 4'd5; end
                4'd5: begin alu_a <= regfile[0]; alu_b <= regfile[1]; alu_op <= 2'd1; state <= 4'd6; end
                4'd6: begin regfile[1] <= y; state <= 4'd7; end
                4'd7: begin alu_a <= regfile[0]; alu_b <= regfile[1]; alu_op <= 2'd2; state <= 4'd8; end
                4'd8: begin regfile[0] <= y; state <= 4'd9; end
                4'd9: begin alu_a <= regfile[0]; alu_b <= regfile[1]; alu_op <= 2'd3; state <= 4'd10; end
                4'd10: begin regfile[1] <= y; state <= 4'd11; end
                4'd11: begin alu_a <= regfile[0]; alu_b <= regfile[0]; alu_op <= 2'd3; state <= 4'd12; end
                4'd12: begin done <= 1'b1; state <= 4'd0; end
                default: state <= 4'd0;
            endcase
        end
    end
endmodule

module tb;
    reg clk, rst_n, start;
    wire [3:0] ra, rb, alu_y;
    wire eq, done;

    cpu_lite u_cpu(.clk(clk), .rst_n(rst_n), .start(start),
                   .ra(ra), .rb(rb), .alu_y(alu_y), .eq(eq), .done(done));

    always #5 clk = ~clk;

    initial begin
        clk = 0; rst_n = 1; start = 0;
        #1 rst_n = 0;
        #3 rst_n = 1;
        #6 start = 1;
        #10 start = 0;
        #7 $display("t=27 ra=%0d rb=%0d alu_y=%0d eq=%b done=%b", ra, rb, alu_y, eq, done);
        #10 $display("t=37 ra=%0d rb=%0d alu_y=%0d eq=%b done=%b", ra, rb, alu_y, eq, done);
        #10 $display("t=47 ra=%0d rb=%0d alu_y=%0d eq=%b done=%b", ra, rb, alu_y, eq, done);
        #10 $display("t=57 ra=%0d rb=%0d alu_y=%0d eq=%b done=%b", ra, rb, alu_y, eq, done);
        #10 $display("t=67 ra=%0d rb=%0d alu_y=%0d eq=%b done=%b", ra, rb, alu_y, eq, done);
        #10 $display("t=77 ra=%0d rb=%0d alu_y=%0d eq=%b done=%b", ra, rb, alu_y, eq, done);
        #10 $display("t=87 ra=%0d rb=%0d alu_y=%0d eq=%b done=%b", ra, rb, alu_y, eq, done);
        #10 $display("t=97 ra=%0d rb=%0d alu_y=%0d eq=%b done=%b", ra, rb, alu_y, eq, done);
        #10 $display("t=107 ra=%0d rb=%0d alu_y=%0d eq=%b done=%b", ra, rb, alu_y, eq, done);
        #10 $display("t=117 ra=%0d rb=%0d alu_y=%0d eq=%b done=%b", ra, rb, alu_y, eq, done);
        #10 $display("t=127 ra=%0d rb=%0d alu_y=%0d eq=%b done=%b", ra, rb, alu_y, eq, done);
        #10 $display("t=137 ra=%0d rb=%0d alu_y=%0d eq=%b done=%b", ra, rb, alu_y, eq, done);
        #10 $display("t=147 ra=%0d rb=%0d alu_y=%0d eq=%b done=%b", ra, rb, alu_y, eq, done);
        $finish;
    end
endmodule
"#;
    assert_eq!(
        run_sim("cpu", sv),
        "t=27 ra=0 rb=0 alu_y=x eq=x done=0\n\
         t=37 ra=3 rb=0 alu_y=x eq=x done=0\n\
         t=47 ra=3 rb=5 alu_y=8 eq=0 done=0\n\
         t=57 ra=3 rb=5 alu_y=8 eq=0 done=0\n\
         t=67 ra=8 rb=5 alu_y=3 eq=0 done=0\n\
         t=77 ra=8 rb=5 alu_y=3 eq=0 done=0\n\
         t=87 ra=8 rb=3 alu_y=0 eq=0 done=0\n\
         t=97 ra=8 rb=3 alu_y=0 eq=0 done=0\n\
         t=107 ra=0 rb=3 alu_y=3 eq=0 done=0\n\
         t=117 ra=0 rb=3 alu_y=3 eq=0 done=0\n\
         t=127 ra=0 rb=3 alu_y=0 eq=1 done=0\n\
         t=137 ra=0 rb=3 alu_y=0 eq=1 done=1\n\
         t=147 ra=0 rb=3 alu_y=0 eq=1 done=1\n"
    );
}

// ── 3. UART-ish shift register / baud generator ──────────────────────────────

/// A UART-style transmitter: an 8-bit shift register sends 0xA5 LSB-first, one bit
/// per DIV=4 baud tick (40 time units), via a 1-bit part-select (`shreg[0:0]`).
/// The bit-select form is `stress_uart_shift_baud`. The displayed `tx`/`busy` values
/// follow from the tick schedule: the start bit at the `tx_start` posedge, then one bit per tick.
#[test]
fn stress_uart_shift_baud_ps() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let sv = r#"module uart_tx #(parameter DIV = 4) (
    input  logic clk,
    input  logic rst_n,
    input  logic tx_start,
    input  logic [7:0] tx_data,
    output logic tx,
    output logic tx_busy
);
    reg [3:0] baud_cnt;
    reg [2:0] bit_cnt;
    reg [7:0] shreg;
    reg tx_line;
    reg busy;

    always @(posedge clk or negedge rst_n) begin
        if (!rst_n) begin
            baud_cnt <= 4'd0;
            bit_cnt  <= 3'd0;
            shreg    <= 8'd0;
            tx_line  <= 1'b1;
            busy     <= 1'b0;
        end else if (tx_start && !busy) begin
            busy     <= 1'b1;
            bit_cnt  <= 3'd0;
            baud_cnt <= 4'd0;
            shreg    <= tx_data;
            tx_line  <= 1'b0;              // start bit
        end else if (busy) begin
            if (baud_cnt == DIV - 1) begin // baud tick
                baud_cnt <= 4'd0;
                tx_line  <= shreg[0:0];    // 1-bit part-select (works)
                shreg    <= {1'b1, shreg[7:1]};
                if (bit_cnt == 3'd7) begin
                    busy    <= 1'b0;
                    bit_cnt <= 3'd0;
                end else begin
                    bit_cnt <= bit_cnt + 3'd1;
                end
            end else begin
                baud_cnt <= baud_cnt + 4'd1;
            end
        end else begin
            baud_cnt <= 4'd0;
        end
    end

    assign tx = tx_line;
    assign tx_busy = busy;
endmodule

module tb;
    reg clk, rst_n, tx_start;
    reg [7:0] tx_data;
    wire tx, tx_busy;
    reg [7:0] rx_buf;

    uart_tx #(.DIV(4)) u_tx(.clk(clk), .rst_n(rst_n), .tx_start(tx_start),
                            .tx_data(tx_data), .tx(tx), .tx_busy(tx_busy));

    always #5 clk = ~clk;

    initial begin
        clk = 0; rst_n = 1; tx_start = 0; tx_data = 8'hA5; rx_buf = 8'h00;
        #1 rst_n = 0;
        #3 rst_n = 1;
        #8 $display("t=12 idle: tx=%b busy=%b", tx, tx_busy);
        #2 tx_start = 1;
        #2 tx_start = 0;
        #1 $display("t=17 start: tx=%b busy=%b", tx, tx_busy);
        #40 rx_buf = {rx_buf[6:0], tx}; $display("t=57 bit0: tx=%b busy=%b", tx, tx_busy);
        #40 rx_buf = {rx_buf[6:0], tx}; $display("t=97 bit1: tx=%b busy=%b", tx, tx_busy);
        #40 rx_buf = {rx_buf[6:0], tx}; $display("t=137 bit2: tx=%b busy=%b", tx, tx_busy);
        #40 rx_buf = {rx_buf[6:0], tx}; $display("t=177 bit3: tx=%b busy=%b", tx, tx_busy);
        #40 rx_buf = {rx_buf[6:0], tx}; $display("t=217 bit4: tx=%b busy=%b", tx, tx_busy);
        #40 rx_buf = {rx_buf[6:0], tx}; $display("t=257 bit5: tx=%b busy=%b", tx, tx_busy);
        #40 rx_buf = {rx_buf[6:0], tx}; $display("t=297 bit6: tx=%b busy=%b", tx, tx_busy);
        #40 rx_buf = {rx_buf[6:0], tx}; $display("t=337 bit7: tx=%b busy=%b", tx, tx_busy);
        #10 $display("t=347 received=%h busy=%b", rx_buf, tx_busy);
        #7 tx_start = 1;
        #10 tx_start = 0;
        #3 $display("t=367 restart: tx=%b busy=%b", tx, tx_busy);
        $finish;
    end
endmodule
"#;
    assert_eq!(
        run_sim("uart", sv),
        "t=12 idle: tx=1 busy=0\n\
         t=17 start: tx=0 busy=1\n\
         t=57 bit0: tx=1 busy=1\n\
         t=97 bit1: tx=0 busy=1\n\
         t=137 bit2: tx=1 busy=1\n\
         t=177 bit3: tx=0 busy=1\n\
         t=217 bit4: tx=0 busy=1\n\
         t=257 bit5: tx=1 busy=1\n\
         t=297 bit6: tx=0 busy=1\n\
         t=337 bit7: tx=1 busy=0\n\
         t=347 received=a5 busy=0\n\
         t=367 restart: tx=0 busy=1\n"
    );
}

/// The SAME UART design with the shifted-out bit read through a plain
/// bit-select (`shreg[0]`) instead of a part-select.  The hand-simulated
/// trace is identical to `stress_uart_shift_baud_ps`:
///   t=12 idle: tx=1 busy=0
///   t=17 start: tx=0 busy=1
///   t=57 bit0: tx=1 busy=1
///   … (identical to the part-select variant)
#[test]
fn stress_uart_shift_baud() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let sv = r#"module uart_tx #(parameter DIV = 4) (
    input  logic clk,
    input  logic rst_n,
    input  logic tx_start,
    input  logic [7:0] tx_data,
    output logic tx,
    output logic tx_busy
);
    reg [3:0] baud_cnt;
    reg [2:0] bit_cnt;
    reg [7:0] shreg;
    reg tx_line;
    reg busy;

    always @(posedge clk or negedge rst_n) begin
        if (!rst_n) begin
            baud_cnt <= 4'd0;
            bit_cnt  <= 3'd0;
            shreg    <= 8'd0;
            tx_line  <= 1'b1;
            busy     <= 1'b0;
        end else if (tx_start && !busy) begin
            busy     <= 1'b1;
            bit_cnt  <= 3'd0;
            baud_cnt <= 4'd0;
            shreg    <= tx_data;
            tx_line  <= 1'b0;              // start bit
        end else if (busy) begin
            if (baud_cnt == DIV - 1) begin // baud tick
                baud_cnt <= 4'd0;
                tx_line  <= shreg[0];      // bit-select
                shreg    <= {1'b1, shreg[7:1]};
                if (bit_cnt == 3'd7) begin
                    busy    <= 1'b0;
                    bit_cnt <= 3'd0;
                end else begin
                    bit_cnt <= bit_cnt + 3'd1;
                end
            end else begin
                baud_cnt <= baud_cnt + 4'd1;
            end
        end else begin
            baud_cnt <= 4'd0;
        end
    end

    assign tx = tx_line;
    assign tx_busy = busy;
endmodule

module tb;
    reg clk, rst_n, tx_start;
    reg [7:0] tx_data;
    wire tx, tx_busy;
    reg [7:0] rx_buf;

    uart_tx #(.DIV(4)) u_tx(.clk(clk), .rst_n(rst_n), .tx_start(tx_start),
                            .tx_data(tx_data), .tx(tx), .tx_busy(tx_busy));

    always #5 clk = ~clk;

    initial begin
        clk = 0; rst_n = 1; tx_start = 0; tx_data = 8'hA5; rx_buf = 8'h00;
        #1 rst_n = 0;
        #3 rst_n = 1;
        #8 $display("t=12 idle: tx=%b busy=%b", tx, tx_busy);
        #2 tx_start = 1;
        #2 tx_start = 0;
        #1 $display("t=17 start: tx=%b busy=%b", tx, tx_busy);
        #40 rx_buf = {rx_buf[6:0], tx}; $display("t=57 bit0: tx=%b busy=%b", tx, tx_busy);
        #40 rx_buf = {rx_buf[6:0], tx}; $display("t=97 bit1: tx=%b busy=%b", tx, tx_busy);
        #40 rx_buf = {rx_buf[6:0], tx}; $display("t=137 bit2: tx=%b busy=%b", tx, tx_busy);
        #40 rx_buf = {rx_buf[6:0], tx}; $display("t=177 bit3: tx=%b busy=%b", tx, tx_busy);
        #40 rx_buf = {rx_buf[6:0], tx}; $display("t=217 bit4: tx=%b busy=%b", tx, tx_busy);
        #40 rx_buf = {rx_buf[6:0], tx}; $display("t=257 bit5: tx=%b busy=%b", tx, tx_busy);
        #40 rx_buf = {rx_buf[6:0], tx}; $display("t=297 bit6: tx=%b busy=%b", tx, tx_busy);
        #40 rx_buf = {rx_buf[6:0], tx}; $display("t=337 bit7: tx=%b busy=%b", tx, tx_busy);
        #10 $display("t=347 received=%h busy=%b", rx_buf, tx_busy);
        #7 tx_start = 1;
        #10 tx_start = 0;
        #3 $display("t=367 restart: tx=%b busy=%b", tx, tx_busy);
        $finish;
    end
endmodule
"#;
    let stdout = run_sim("uart_bs", sv);
    assert_eq!(
        stdout,
        "t=12 idle: tx=1 busy=0\n\
         t=17 start: tx=0 busy=1\n\
         t=57 bit0: tx=1 busy=1\n\
         t=97 bit1: tx=0 busy=1\n\
         t=137 bit2: tx=1 busy=1\n\
         t=177 bit3: tx=0 busy=1\n\
         t=217 bit4: tx=0 busy=1\n\
         t=257 bit5: tx=1 busy=1\n\
         t=297 bit6: tx=0 busy=1\n\
         t=337 bit7: tx=1 busy=0\n\
         t=347 received=a5 busy=0\n\
         t=367 restart: tx=0 busy=1\n"
    );
}

// ── 4. Wide combinational tree ───────────────────────────────────────────────

/// A 64-bit combinational design: a two-stage adder chain, a 4-way mux over
/// `{a, b, sum2, d}`, a 64-bit reduction XOR and an 8-input casez priority encoder.
/// Each display shows the settled comb values one tick after its stimulus; the
/// sum `(2^64-1)+2` wraps to 1.
#[test]
fn stress_wide_comb_tree() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let sv = r#"module tb;
    reg [63:0] a, b, c, d;
    reg [1:0] sel;
    reg [7:0] prio;
    reg [2:0] enc;
    wire [63:0] sum1, sum2, muxed;
    wire parity;

    assign sum1  = a + b;
    assign sum2  = sum1 + c;             // adder chain: reads sum1
    assign muxed = (sel == 2'd0) ? a :
                   (sel == 2'd1) ? b :
                   (sel == 2'd2) ? sum2 : d;
    assign parity = ^sum2;               // 64-bit reduction XOR

    always_comb begin
        casez (prio)
            8'b1???????: enc = 3'd7;
            8'b01??????: enc = 3'd6;
            8'b001?????: enc = 3'd5;
            8'b0001????: enc = 3'd4;
            8'b00001???: enc = 3'd3;
            8'b000001??: enc = 3'd2;
            8'b0000001?: enc = 3'd1;
            8'b00000001: enc = 3'd0;
            default: enc = 3'd0;
        endcase
    end

    initial begin
        a = 64'd1; b = 64'd2; c = 64'd3; d = 64'd4;
        sel = 2'd2; prio = 8'b0010_0000;
        #1 $display("t=1 sum1=%0d sum2=%0d muxed=%0d parity=%b enc=%0d", sum1, sum2, muxed, parity, enc);
        sel = 2'd3; a = 64'hFFFF_FFFF_FFFF_FFFF;
        #1 $display("t=2 sum1=%0d sum2=%0d muxed=%0d parity=%b enc=%0d", sum1, sum2, muxed, parity, enc);
        sel = 2'd0;
        #1 $display("t=3 sum1=%0d sum2=%0d muxed=%0d parity=%b", sum1, sum2, muxed, parity);
        prio = 8'b0000_0010;
        #1 $display("t=4 enc=%0d", enc);
        prio = 8'b1000_0000;
        #1 $display("t=5 enc=%0d", enc);
        prio = 8'b0000_0000;
        #1 $display("t=6 enc=%0d", enc);
        $finish;
    end
endmodule
"#;
    assert_eq!(
        run_sim("comb", sv),
        "t=1 sum1=3 sum2=6 muxed=6 parity=0 enc=5\n\
         t=2 sum1=1 sum2=4 muxed=4 parity=1 enc=5\n\
         t=3 sum1=1 sum2=4 muxed=18446744073709551615 parity=1\n\
         t=4 enc=1\n\
         t=5 enc=7\n\
         t=6 enc=0\n"
    );
}

// ── 5. Multi-instance generate ────────────────────────────────────────────────

/// A parameterized counter instantiated four times in a generate loop, each with
/// its own WIDTH, proving per-iteration parameter propagation and that generated
/// instances run. Each counter resets to WIDTH and then increments once per posedge.
#[test]
fn stress_gen_loop_instances() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let sv = r#"module gen_counter #(parameter WIDTH = 4) (
    input logic clk, input logic rst_n,
    output logic [WIDTH-1:0] cnt
);
    always @(posedge clk or negedge rst_n) begin
        if (!rst_n) cnt <= WIDTH;
        else cnt <= cnt + 1;
    end
endmodule

module tb;
    reg clk, rst_n;
    wire [7:0] cnts [0:3];
    genvar i;
    for (i = 0; i < 4; i = i + 1) begin : g
        gen_counter #(.WIDTH(i + 4)) u(.clk(clk), .rst_n(rst_n), .cnt(cnts[i]));
    end

    always #5 clk = ~clk;

    initial begin
        clk = 0; rst_n = 1;
        #1 rst_n = 0;
        #3 rst_n = 1;
        #8 $display("t=12 cnts=%0d %0d %0d %0d", cnts[0], cnts[1], cnts[2], cnts[3]);
        #10 $display("t=22 cnts=%0d %0d %0d %0d", cnts[0], cnts[1], cnts[2], cnts[3]);
        #10 $display("t=32 cnts=%0d %0d %0d %0d", cnts[0], cnts[1], cnts[2], cnts[3]);
        $finish;
    end
endmodule
"#;
    let stdout = run_sim("genloop", sv);
    assert_eq!(
        stdout,
        "t=12 cnts=5 6 7 8\nt=22 cnts=6 7 8 9\nt=32 cnts=7 8 9 10\n"
    );
}
