`timescale 1ns/1ns
// simb-cells: readers of unpacked array cells at constant and run-time
// indices see every change of the cells, however the cells are written.
module tb;
  logic clk = 0;
  always #5 clk = ~clk;

  // Written by element-shadowed nonblocking stores (one always_ff).
  logic [7:0] xs [0:3] = '{default: 8'd0};
  // Written by element-shadowed nonblocking stores; also read at a run-time index.
  logic [7:0] ws [0:3] = '{default: 8'd0};
  // Written by nonblocking stores of two processes; also read at a run-time index.
  logic [7:0] ys [0:3] = '{default: 8'd0};
  // Written by blocking stores and a task through ref; also read at a run-time index.
  logic [7:0] zs [0:3] = '{default: 8'd0};
  // Written by blocking stores and force; also read at a run-time index.
  logic [7:0] fs [0:3] = '{default: 8'd0};
  int unsigned rd = 0;

  wire [7:0] xa = xs[3];
  logic [7:0] xc;
  always_comb xc = xs[2] ^ 8'h80;
  wire [7:0] wr = ws[rd];
  wire [7:0] yr = ys[rd];
  logic [7:0] yc;
  always_comb yc = ys[1] + ys[rd];
  wire [7:0] zr = zs[rd];
  wire [7:0] z2 = zs[2];
  wire [7:0] fr = fs[rd];
  wire [7:0] f2 = fs[2];

  int n_x2 = 0, n_x1w = 0, n_y2 = 0, n_yr = 0, n_z1 = 0, n_zr = 0, n_f1 = 0, n_fr = 0, n_wr = 0, n_rose = 0;
  always @(xs[2]) n_x2++;
  initial forever begin
    wait (xs[1] == 8'd3);
    n_x1w++;
    @(xs[1]);
  end
  always @(ws[rd]) n_wr++;
  always @(ys[2]) n_y2++;
  always @(ys[rd]) n_yr++;
  always @(zs[1]) n_z1++;
  always @(zs[rd]) n_zr++;
  always @(fs[1]) n_f1++;
  always @(fs[rd]) n_fr++;

  always_ff @(posedge clk) begin
    xs[0] <= xs[0] + 8'd1;
    for (int i = 1; i < 4; i++) xs[i] <= xs[i-1];
  end
  always_ff @(posedge clk) begin
    ws[0] <= ws[0] + 8'd2;
    for (int i = 1; i < 4; i++) ws[i] <= ws[i-1];
  end
  always @(posedge clk) ys[0] <= xs[1];
  always @(posedge clk) begin
    ys[1] <= ys[0];
    ys[2] <= ys[1];
  end

  task automatic bump(ref logic [7:0] c);
    c = c + 8'd5;
  endtask

  // Cells in concurrent assertions and in a sampled value function.
  a_shift: assert property (@(posedge clk) xs[1] == $past(xs[0]))
    else $display("%0t a_shift failed", $time);
  a_two: assert property (@(posedge clk) xs[2] != 8'd2)
    else $display("%0t a_two failed xs[2]=%0d", $time, $sampled(xs[2]));
  always @(posedge clk) if ($rose(xs[2][0])) n_rose++;

  // Declaration initializers wake no process here and do in some tools (an
  // update event at time 0); count from time 1, after every time-0 event.
  initial begin
    #1 {n_x2, n_x1w, n_y2, n_yr, n_z1, n_zr, n_f1, n_fr, n_wr, n_rose} = '0;
  end

  initial $monitor("%0t monitor xs[3]=%0d zs[2]=%0d fs[2]=%0d", $time, xs[3], zs[2], fs[2]);

  initial begin
    #2 zs[1] = 8'd7;
    fs[1] = 8'd8;
    #10 bump(zs[1]);
    #10 rd = 1;
    #10 bump(zs[rd]);
    #10 force fs[2] = 8'd99;
    #10 force fs[1] = xs[0];
    #20 release fs[2];
    release fs[1];
    #10 zs[2] = 8'd4;
    fs[2] = 8'd5;
    rd = 2;
    #30 $finish;
  end

  always @(negedge clk)
    if ($time != 0) $strobe("%0t xs=%0d,%0d,%0d,%0d xa=%0d xc=%0d ws=%0d,%0d,%0d wr=%0d ys=%0d,%0d,%0d yr=%0d yc=%0d zs=%0d,%0d,%0d zr=%0d z2=%0d fs=%0d,%0d,%0d fr=%0d f2=%0d n=%0d,%0d,%0d,%0d,%0d,%0d,%0d,%0d,%0d rose=%0d",
            $time, xs[0], xs[1], xs[2], xs[3], xa, xc, ws[0], ws[1], ws[2], wr, ys[0], ys[1], ys[2], yr, yc,
            zs[0], zs[1], zs[2], zr, z2, fs[0], fs[1], fs[2], fr, f2,
            n_x2, n_x1w, n_y2, n_yr, n_z1, n_zr, n_f1, n_fr, n_wr, n_rose);
endmodule
