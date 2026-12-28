// Decision T1-D19 (portable): the iterations of one continuous assignment of
// a loop generate construct are separate processes, evaluated in any order
// within the time slot in which their inputs change. llg evaluates the
// iterations of one statement of a module instance, with the intermediates
// that feed them, in one group; every reader here sees only settled values,
// so the output is the same in any order the text allows: $strobe and
// $monitor print in the Postponed region, a clocked process reads outputs
// whose inputs changed half a clock earlier, and a concurrent assertion
// samples them in the Preponed region.
//
// IEEE 1800-2009 27.4 (SystemVerilog-1800-2009.txt L46110-46111): "A loop
//   generate construct permits a generate block to be instantiated multiple
//   times using syntax that is similar to a for loop statement."
// IEEE 1800-2009 4.9.1 (L3507-3508): "A continuous assignment statement (see
//   10.3) corresponds to a process, sensitive to the source elements in the
//   expression."
// IEEE 1800-2009 4.7 (L3465-3466):
//   "One source of nondeterminism is the fact that active events can be taken
//   off the Active or Reactive event region and processed in any order."
// IEEE 1800-2009 4.4.2.9 (L3210): "$monitor, $strobe and other similar events
//   are scheduled in the Postponed region."
`timescale 1ns/1ns
module lanes #(parameter int N = 8) (input logic [2*N-1:0] code, input logic [8*N-1:0] arg,
                                     output wire [N-1:0] neg, output wire [9*N-1:0] prod);
  for (genvar c = 0; c < N; c++) begin : gen_lane
    wire [1:0] t;
    assign t = code[2*c+:2];
    assign neg[c] = t[0] && t[1];
    assign prod[9*c+:9] = {9{t[0]}} & ({arg[8*c+7], arg[8*c+:8]} ^ {9{t[1]}});
  end
endmodule

module tb;
  logic clk = 1'b0;
  logic [15:0] code;
  logic [63:0] arg;
  wire [7:0] neg;
  wire [71:0] prod;
  logic [71:0] seen;
  lanes u(.code(code), .arg(arg), .neg(neg), .prod(prod));
  always #5 clk = ~clk;
  always @(posedge clk) begin
    seen <= prod;
    $display("%0t clocked neg=%b prod=%h", $time, neg, prod);
  end
  assert property (@(posedge clk) neg == {code[15] & code[14], code[13] & code[12],
                                          code[11] & code[10], code[9] & code[8],
                                          code[7] & code[6], code[5] & code[4],
                                          code[3] & code[2], code[1] & code[0]})
    else $display("%0t assertion failed", $time);
  initial $monitor("%0t monitor neg=%b prod=%h", $time, neg, prod);
  initial begin
    code = 16'h0000;
    arg = 64'h0;
    #2 code = 16'b11_01_00_11_01_01_11_00;
    arg = 64'h80_7f_01_ff_10_ef_33_cc;
    $strobe("%0t strobe neg=%b prod=%h", $time, neg, prod);
    #10 code[5:2] = 4'b1111;
    $strobe("%0t strobe neg=%b prod=%h", $time, neg, prod);
    #10 arg[31:16] = 16'h5aa5;
    code = 16'b01_01_01_01_11_11_11_11;
    $strobe("%0t strobe neg=%b prod=%h", $time, neg, prod);
    #10 $display("%0t seen=%h", $time, seen);
    $finish;
  end
endmodule
