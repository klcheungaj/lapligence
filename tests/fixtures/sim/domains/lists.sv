// Clock domains: edge lists. Processes with the same list (the same signals
// and edges in the same order) share a domain; a process whose list names
// the same clock with other edges, or in another order, has a domain of its
// own. A reset and a clock edge in one time step wake both domains once.
`timescale 1ns/1ns
module tb;
  bit clk, rst_n = 1'b1;
  logic [3:0] c1, c2, c3;
  always_ff @(posedge clk or negedge rst_n)
    if (!rst_n) c1 <= 4'd0;
    else c1 <= c1 + 4'd1;
  always_ff @(posedge clk) c2 <= c1;
  always_ff @(posedge clk or negedge rst_n)
    if (!rst_n) c3 <= 4'd0;
    else c3 <= c2;
  always @(posedge clk or negedge rst_n)
    $display("%0t list rst_n=%b c1=%0d c2=%0d c3=%0d", $time, rst_n, c1, c2, c3);
  always @(posedge clk) $display("%0t pos c1=%0d", $time, c1);
  always @(negedge rst_n or posedge clk) $display("%0t swapped rst_n=%b", $time, rst_n);
  always @(clk) $display("%0t any clk=%b", $time, clk);
  initial begin
    #2 rst_n = 1'b0;
    #2 rst_n = 1'b1;
    repeat (3) begin
      #5 clk = 1'b1;
      #5 clk = 1'b0;
    end
    #5 begin
      rst_n = 1'b0;
      clk = 1'b1;
    end
    #5 begin
      rst_n = 1'b1;
      clk = 1'b0;
    end
    #1 $display("%0t end c1=%0d c2=%0d c3=%0d", $time, c1, c2, c3);
    $finish;
  end
endmodule
