// Under VPI a net with one continuous driver stays a net object with its
// driver and loads, and a value put on it holds until its driver changes.
module tb;
  reg a;
  wire w;
  assign w = a;
  wire y;
  assign y = ~w;
  initial begin
    a = 1'b1;
    #1 $plain_check;
    $display("1 w=%b", w);
    #1 $display("2 w=%b y=%b", w, y);
    a = 1'bx;
    #1 $display("3 w=%b y=%b", w, y);
    $finish;
  end
endmodule
