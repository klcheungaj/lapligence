// A reduction tree whose levels are generate loops: each level adds pairs of
// the level below into one net, an odd last element passes through
// sign-extended. Inputs start as x, change in one element, in all, and to x.
`timescale 1ns / 1ps
module adder_tree #(
    parameter  int N    = 7,
    parameter  int IN_W = 6,
    localparam int L    = $clog2(N)
) (
    input  wire [N*IN_W-1:0] s_data,
    output wire [IN_W+L-1:0] m_data
);
  function automatic int lvl_n(input int l);
    int n;
    n = N;
    for (int k = 0; k < l; k++) begin
      n = (n + 1) / 2;
    end
    return n;
  endfunction

  for (genvar l = 0; l <= L; l++) begin : gen_lvl
    localparam int NL = lvl_n(l);
    localparam int WL = IN_W + l;
    wire [NL*WL-1:0] data;
    if (l == 0) begin : gen_in
      assign data = s_data;
    end else begin : gen_node
      localparam int NP = lvl_n(l - 1);
      localparam int WP = IN_W + l - 1;
      for (genvar j = 0; j < NL; j++) begin : gen_elem
        wire [WP-1:0] a;
        assign a = gen_lvl[l-1].data[(2*j)*WP+:WP];
        if (2 * j + 1 < NP) begin : gen_pair
          wire [WP-1:0] b;
          assign b = gen_lvl[l-1].data[(2*j+1)*WP+:WP];
          assign data[j*WL+:WL] = {a[WP-1], a} + {b[WP-1], b};
        end else begin : gen_pass
          assign data[j*WL+:WL] = {a[WP-1], a};
        end
      end
    end
  end
  assign m_data = gen_lvl[L].data;
endmodule

module tb;
  logic [41:0] s;
  wire  [ 8:0] sum;

  adder_tree u (
      .s_data(s),
      .m_data(sum)
  );

  initial begin
    #1 $display("0 sum=%b", sum);
    s = {6'd1, 6'd2, 6'd3, 6'd4, 6'd5, 6'd6, 6'd7};
    #1 $display("1 sum=%0d", $signed(sum));
    s[11:6] = 6'h3f;
    #1 $display("2 sum=%0d", $signed(sum));
    s = {7{6'h20}};
    #1 $display("3 sum=%0d", $signed(sum));
    s = {7{6'h1f}};
    #1 $display("4 sum=%0d", $signed(sum));
    s[29:24] = 6'b00x000;
    #1 $display("5 sum=%b", sum);
    s[29:24] = 6'd9;
    #1 $display("6 sum=%0d", $signed(sum));
    $finish;
  end
endmodule
