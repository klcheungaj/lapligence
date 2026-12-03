// Variables that keep queued nonblocking updates: each one has a clocked
// nonblocking update like the shadowed ones and one more writer or a
// consumer of each write. `plain` is the shadowed control. The clock starts
// at time 1, after every procedure waits.
`timescale 1ns / 1ns
module tb;
  logic clk;
  logic [3:0] plain = 4'd0;
  logic [3:0] monitored = 4'd0;
  logic [3:0] sampled = 4'd0;
  logic [3:0] blocking = 4'd0;
  logic [3:0] second = 4'd0;
  logic [3:0] forked = 4'd0;
  logic [3:0] tasked = 4'd0;
  logic [3:0] delayed = 4'd0;
  logic [3:0] evented = 4'd0;
  logic [3:0] forced = 4'd0;
  logic [3:0] by_ref = 4'd0;

  clocking cb @(posedge clk);
    input #1 sampled;
  endclocking

  task automatic bump(ref logic [3:0] v);
    v = v + 4'd1;
  endtask
  task automatic late_update();
    tasked <= tasked + 4'd2;
  endtask

  always @(posedge clk) begin
    plain <= plain + 4'd1;
    monitored <= monitored + 4'd1;
    monitored <= monitored + 4'd2;
    sampled <= sampled + 4'd1;
    blocking <= blocking + 4'd1;
    second <= second + 4'd1;
    forked <= forked + 4'd1;
    tasked <= tasked + 4'd1;
    delayed <= delayed + 4'd1;
    evented <= evented + 4'd1;
    forced <= forced + 4'd1;
    by_ref <= by_ref + 4'd1;
  end

  initial $monitor("%0t monitored=%0d", $time, monitored);
  always @(cb) $display("%0t cb.sampled=%0d", $time, cb.sampled);
  always @(negedge clk) blocking = blocking + 4'd4;
  always @(negedge clk) second <= second + 4'd2;
  always @(negedge clk) fork
    forked <= forked + 4'd2;
  join_none
  always @(negedge clk) late_update();
  always @(negedge clk) delayed <= #1 delayed + 4'd2;
  always @(negedge clk) evented <= repeat (1) @(negedge clk) evented + 4'd2;
  always @(negedge clk) bump(by_ref);
  initial begin
    #13 force forced = 4'd9;
    #10 release forced;
  end

  always @(negedge clk)
    $strobe("%0t plain=%0d blocking=%0d second=%0d forked=%0d tasked=%0d delayed=%0d evented=%0d forced=%0d by_ref=%0d",
            $time, plain, blocking, second, forked, tasked, delayed, evented, forced, by_ref);

  initial begin
    #1 clk = 0;
    repeat (4) begin
      #4 clk = 1;
      #6 clk = 0;
    end
    #2 $finish;
  end
endmodule
