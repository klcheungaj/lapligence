// Arrays whose element updates keep their queued records, each updated by
// the same clocked procedure as the control array `plain`, which keeps
// shadows: one `$monitor` reports, one has more cells than the shadow
// table threshold, and the others have one more writer: a blocking element
// assignment, a nonblocking element assignment of a second procedure, a
// whole-array nonblocking assignment, a delayed nonblocking element
// assignment, a `force` of an element, a whole-array `output` actual of a
// task and an element `ref` actual of a task. The clock starts at time 1,
// after every procedure waits.
`timescale 1ns / 1ns
module tb;
  logic clk;
  int i = 0;
  logic [3:0] plain[0:1] = '{default: 4'd0};
  logic [3:0] monitored[0:1] = '{default: 4'd0};
  logic [3:0] oversized[0:256] = '{default: 4'd0};
  logic [3:0] blocking[0:1] = '{default: 4'd0};
  logic [3:0] second[0:1] = '{default: 4'd0};
  logic [3:0] whole[0:1] = '{default: 4'd0};
  logic [3:0] source_array[0:1] = '{4'd7, 4'd8};
  logic [3:0] delayed[0:1] = '{default: 4'd0};
  logic [3:0] forced[0:1] = '{default: 4'd0};
  logic [3:0] passed[0:1] = '{default: 4'd0};
  logic [3:0] by_ref[0:1] = '{default: 4'd0};

  task automatic put(output logic [3:0] o[0:1]);
    o = '{4'd9, 4'd9};
  endtask
  task automatic bump(ref logic [3:0] v);
    v = v + 4'd4;
  endtask

  always @(posedge clk) begin
    plain[i] <= plain[i] + 4'd1;
    monitored[i] <= monitored[i] + 4'd1;
    oversized[i] <= oversized[i] + 4'd1;
    blocking[i] <= blocking[i] + 4'd1;
    second[i] <= second[i] + 4'd1;
    whole[i] <= whole[i] + 4'd1;
    delayed[i] <= delayed[i] + 4'd1;
    forced[i] <= forced[i] + 4'd1;
    passed[i] <= passed[i] + 4'd1;
    by_ref[i] <= by_ref[i] + 4'd1;
    $strobe("%0t plain=%0d oversized=%0d blocking=%0d second=%0d whole=%0d delayed=%0d",
            $time, plain[0], oversized[0], blocking[0], second[0], whole[0], delayed[0]);
    $strobe("%0t forced=%0d passed=%0d by_ref=%0d", $time, forced[0], passed[0], by_ref[0]);
  end
  always @(negedge clk) second[1] <= second[0];
  always @(negedge clk) delayed[1] <= #1 delayed[0];

  initial $monitor("%0t monitored=%0d %0d", $time, monitored[0], monitored[1]);
  initial #11 whole <= source_array;
  initial begin
    #1 clk = 0;
    #4 clk = 1;
    #6 clk = 0;
    blocking[0] = 4'd5;
    force forced[0] = 4'd6;
    put(passed);
    bump(by_ref[0]);
    #4 clk = 1;
    #6 clk = 0;
    release forced[0];
    #4 clk = 1;
    #6 clk = 0;
    #2 $finish;
  end
endmodule
