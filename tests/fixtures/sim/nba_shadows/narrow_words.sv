// Nonblocking updates of variables of 1 to 64 bits and of one wider than 64
// bits, each written only by the clocked procedure below: several updates
// per edge, updates that change a variable and then set it back, X and Z
// bits, signed values, and the cells of an array. $strobe prints the
// committed values of every edge, a continuous assignment reads two of them,
// and a waiter per variable counts its update events at the edges where each
// variable changes at most once.
`timescale 1ns / 1ns
module tb;
  logic clk = 0;
  logic [7:0] d = 8'h00;
  logic [1:0] mode = 2'd0;
  logic [1:0] j = 2'd0;

  logic b1 = 1'b0;
  logic signed [7:0] s8 = 8'sd0;
  logic [31:0] w32 = 32'd0;
  logic [32:0] w33 = 33'd0;
  logic signed [62:0] s63 = 63'sd0;
  logic [63:0] w64 = 64'd0;
  logic [64:0] w65 = 65'd0;
  logic [63:0] m[0:3] = '{4{64'd0}};

  wire [31:0] sum = w32 + w64[63:32];

  int n_b1 = 0, n_s8 = 0, n_w32 = 0, n_w33 = 0, n_s63 = 0, n_w64 = 0, n_w65 = 0;
  int n_m0 = 0, n_m1 = 0, n_m2 = 0, n_m3 = 0, n_sum = 0;

  always @(posedge clk) begin
    case (mode)
      2'd0: begin
        // Every variable changes; the earlier update of each is overridden.
        b1 <= d[0];
        b1 <= ~d[0];
        s8 <= -$signed(d);
        w32 <= {4{d}};
        w33 <= {1'b1, {4{d}}};
        s63 <= -63'sd3 * $signed({55'd0, d});
        w64 <= {8{d}};
        w65 <= {1'b1, {8{d}}};
        m[j] <= {8{d}};
        m[j + 2'd1] <= {8{~d}};
      end
      2'd1: begin
        // Each variable changes and then is set back: no update event.
        if (d[0]) b1 <= ~b1;
        if (d[0]) b1 <= b1;
        if (d[0]) s8 <= s8 + 8'sd1;
        if (d[0]) s8 <= s8;
        if (d[0]) w32 <= ~w32;
        if (d[0]) w32 <= w32;
        if (d[0]) w33 <= w33 + 33'd1;
        if (d[0]) w33 <= w33;
        if (d[0]) s63 <= -s63;
        if (d[0]) s63 <= s63;
        if (d[0]) w64 <= 64'hx;
        if (d[0]) w64 <= w64;
        if (d[0]) w65 <= 65'h0;
        if (d[0]) w65 <= w65;
        if (d[0]) m[j] <= 64'd0;
        if (d[0]) m[j] <= m[j];
      end
      2'd2: begin
        // X and Z bits, and the most negative values.
        b1 <= 1'bz;
        s8 <= 8'sh80;
        w32 <= {16'hzzzz, d, 8'hxx};
        w33 <= 33'h1_xxxx_zzzz;
        s63 <= $signed({1'b1, 62'd0});
        w64 <= {32'hx, 32'hdead_beef};
        w65 <= {1'bz, 64'hffff_ffff_ffff_ffff};
        m[j] <= 64'hzzzz_0000_xxxx_ffff;
      end
      default: begin
        // Back to known values, one cell after another.
        b1 <= 1'b1;
        s8 <= 8'sd127;
        w32 <= 32'hffff_ffff;
        w33 <= 33'h1_ffff_ffff;
        s63 <= 63'sh3fff_ffff_ffff_ffff;
        w64 <= 64'hffff_ffff_ffff_ffff;
        w65 <= 65'h0;
        for (int k = 0; k < 4; k++) m[k] <= 64'd1 << (k * 16);
      end
    endcase
    $strobe("%0t strobe: b1=%b s8=%0d w32=%h w33=%h s63=%0d w64=%h w65=%h m=%h %h %h %h sum=%h",
            $time, b1, s8, w32, w33, s63, w64, w65, m[0], m[1], m[2], m[3], sum);
  end

  // Mode 1 changes variables and sets them back, which leaves no update event
  // after the region; the counts skip those edges.
  initial begin
    #1;
    fork
      forever begin @(b1); if (mode != 2'd1) n_b1++; end
      forever begin @(s8); if (mode != 2'd1) n_s8++; end
      forever begin @(w32); if (mode != 2'd1) n_w32++; end
      forever begin @(w33); if (mode != 2'd1) n_w33++; end
      forever begin @(s63); if (mode != 2'd1) n_s63++; end
      forever begin @(w64); if (mode != 2'd1) n_w64++; end
      forever begin @(w65); if (mode != 2'd1) n_w65++; end
      forever begin @(m[0]); if (mode != 2'd1) n_m0++; end
      forever begin @(m[1]); if (mode != 2'd1) n_m1++; end
      forever begin @(m[2]); if (mode != 2'd1) n_m2++; end
      forever begin @(m[3]); if (mode != 2'd1) n_m3++; end
      forever begin @(sum); if (mode != 2'd1) n_sum++; end
    join
  end

  task automatic edge_with(input logic [1:0] mo, input logic [7:0] dv, input logic [1:0] jv);
    mode = mo;
    d = dv;
    j = jv;
    #5 clk = 1'b1;
    #5 clk = 1'b0;
  endtask

  initial begin
    edge_with(2'd0, 8'h5a, 2'd0);
    edge_with(2'd1, 8'h01, 2'd0);
    edge_with(2'd1, 8'h00, 2'd1);
    edge_with(2'd0, 8'ha5, 2'd2);
    edge_with(2'd2, 8'h3c, 2'd3);
    edge_with(2'd1, 8'h01, 2'd3);
    edge_with(2'd3, 8'h00, 2'd0);
    edge_with(2'd3, 8'h00, 2'd0);
    $display("events: b1=%0d s8=%0d w32=%0d w33=%0d s63=%0d w64=%0d w65=%0d m=%0d %0d %0d %0d sum=%0d",
             n_b1, n_s8, n_w32, n_w33, n_s63, n_w64, n_w65, n_m0, n_m1, n_m2, n_m3, n_sum);
    $finish;
  end
endmodule
