// Forcing a net, or a port net merged with it, keeps the net resolved: a
// released net takes its driver's value at once. The unforced net beside
// them is driven by the same value.
module child(input wire i, output wire o);
  assign o = ~i;
endmodule
module tb;
  reg a;
  wire f;
  assign f = a;
  wire p;
  assign p = a;
  wire s;
  assign s = a;
  wire so;
  child u(.i(s), .o(so));
  initial begin
    a = 1'b0;
    #1 force f = 1'b1;
    force u.i = 1'b1;
    #1 $display("forced f=%b p=%b u.i=%b so=%b", f, p, u.i, so);
    a = 1'b1;
    #1 $display("driven f=%b p=%b u.i=%b so=%b", f, p, u.i, so);
    a = 1'b0;
    #1 $display("held f=%b p=%b u.i=%b so=%b", f, p, u.i, so);
    release f;
    release u.i;
    $display("released f=%b p=%b u.i=%b", f, p, u.i);
    #1 $display("after f=%b p=%b u.i=%b so=%b", f, p, u.i, so);
    $finish;
  end
endmodule
