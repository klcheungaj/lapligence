// simb-scopes: frame cells that own nothing (packed locals of at most 64
// bits, reals) beside cells that do (wider packed locals), across
// suspension, return, named-block disable, loop exits, repeated calls to one
// frame, a killed process and $finish.
`timescale 1ns/1ns
module tb;
  int killed;

  task automatic cells(input int n, output int sum, output logic [99:0] last);
    int count;
    real quarter;
    logic [99:0] wide;
    count = 0;
    quarter = 0.25;
    wide = 100'(n) << 90;
    sum = 0;
    for (int i = 0; i < 8; i++) begin : body
      logic [7:0] low;
      logic [69:0] big;
      low = 8'(i * 3);
      big = {6'(i), 64'hFFFF_0000_FFFF_0000};
      #1;
      if (i == n) break;
      if (i % 2 == 0) continue;
      count += low - i;
      wide = wide + big;
      sum += int'(quarter * i);
      if (count > 20) begin : early
        last = wide;
        return;
      end
    end
    last = wide ^ 100'(count);
  endtask

  task automatic stopper(input int k, output int got);
    got = 0;
    begin : outer
      logic [65:0] w;
      int c;
      w = '1;
      for (c = 0; c < 10; c++) begin
        logic [3:0] nib;
        nib = 4'(c);
        #1;
        got += nib + int'(w[65:64]);
        if (c == k) disable outer;
        w = w >> 1;
      end
      got = -1;
    end
  endtask

  initial begin : main
    int s;
    logic [99:0] l;
    cells(3, s, l);
    $display("cells3 %0d %h at %0t", s, l, $time);
    cells(20, s, l);
    $display("cells20 %0d %h at %0t", s, l, $time);
    cells(3, s, l);
    $display("again %0d %h at %0t", s, l, $time);
    stopper(4, s);
    $display("stopper %0d at %0t", s, $time);
    fork
      begin : victim
        logic [80:0] big;
        int low;
        big = '1;
        low = 5;
        #2;
        killed = low + int'(big[80:78]);
        #10;
        killed = -1;
      end
      #3;
    join_any
    disable fork;
    $display("killed %0d at %0t", killed, $time);
    begin
      logic [127:0] w;
      int n;
      w = 128'h1234;
      n = 9;
      #1;
      $display("final %0d %h at %0t", n, w, $time);
      $finish;
    end
  end
endmodule
