`timescale 1ns/1ns
// Copies whose targets something other than a value read of the instance's
// own processes observes keep their storage: `$monitor`, a hierarchical name,
// a function, a concurrent assertion, a sampled value function, `$strobe`, an
// edge and a level wait. A plain copy beside them is forwarded.
module m (input logic clk);
  logic [7:0] q = 8'h00;
  wire [7:0] wmon, whier, wfun, wassert, wsampled, wstrobe, wwait, wplain;
  wire e1;
  assign wmon = q;
  assign whier = q;
  assign wfun = q;
  assign wassert = q;
  assign wsampled = q;
  assign wstrobe = q;
  assign wwait = q;
  assign wplain = q;
  assign e1 = q[1];
  function automatic logic [7:0] next();
    return wfun + 8'h01;
  endfunction
  logic [7:0] f, s, p;
  always_ff @(posedge clk) begin
    q <= q + 8'h01;
    f <= next();
    s <= $sampled(wsampled);
    p <= wplain;
  end
  initial $monitor("%0t monitor wmon=%h", $time, wmon);
  a1: assert property (@(posedge clk) wassert != 8'hff) else $display("%0t assert wassert", $time);
  always @(posedge e1) $display("%0t edge f=%h s=%h p=%h", $time, f, s, p);
  initial begin
    wait (wwait == 8'h03);
    $display("%0t waited wwait=%h", $time, wwait);
  end
  always @(negedge clk) $strobe("%0t strobe wstrobe=%h", $time, wstrobe);
endmodule

module tb;
  logic clk = 1'b0;
  m u(.clk(clk));
  always #5 clk = ~clk;
  initial begin
    #72 $display("%0t hier whier=%h", $time, u.whier);
    $finish;
  end
endmodule
