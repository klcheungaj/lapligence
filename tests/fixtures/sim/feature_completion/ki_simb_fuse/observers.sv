`timescale 1ns/1ns
// Intermediates that only one assignment of their module reads, observed in
// each instance by something else: $monitor, a hierarchical reference, force
// and release, a concurrent assertion, a sampled value, a wait, and an output
// port. The instance `ctl` is observed by nothing.

module unit(input logic [7:0] x, output logic [7:0] y);
  logic [7:0] t;
  assign t = x + 8'd1;
  assign y = t ^ 8'h3c;
endmodule

// t leaves the module through a port connected to a part of a wider signal.
module unit_port(input logic [7:0] x, output logic [7:0] y, output logic [7:0] t);
  assign t = x + 8'd1;
  assign y = t ^ 8'h3c;
endmodule

module tb;
  logic clk = 1'b0;
  logic [7:0] x;
  wire [7:0] y_ctl, y_mon, y_hier, y_force, y_assert, y_sampled, y_wait, y_port;
  wire [15:0] wide_port;

  unit ctl(.x(x), .y(y_ctl));
  unit mon(.x(x), .y(y_mon));
  unit hier(.x(x), .y(y_hier));
  unit frc(.x(x), .y(y_force));
  unit asr(.x(x), .y(y_assert));
  unit smp(.x(x), .y(y_sampled));
  unit wt(.x(x), .y(y_wait));
  unit_port prt(.x(x), .y(y_port), .t(wide_port[11:4]));

  always #5 clk = ~clk;

  initial $monitor("%0t monitor t %h", $time, mon.t);

  always @(hier.t) $display("%0t hier t %h", $time, hier.t);

  property never_zero;
    @(posedge clk) asr.t != 8'h00;
  endproperty
  assert property (never_zero) else $display("%0t assertion failed t %h", $time, asr.t);

  always @(posedge clk) begin
    if ($rose(smp.t[0])) $display("%0t sampled t rose %h", $time, smp.t);
  end

  initial begin
    wait (wt.t == 8'h21);
    $display("%0t wait t %h", $time, wt.t);
  end

  task automatic show(input string tag);
    $display("%s %0t: %h %h %h %h %h %h %h %h %h", tag, $time, y_ctl, y_mon, y_hier, y_force,
             y_assert, y_sampled, y_wait, y_port, wide_port);
  endtask

  initial begin
    x = 8'h10;
    #3 show("s1");
    x = 8'h20;
    #3 show("s2");
    force frc.t = 8'h55;
    #3 show("s3");
    x = 8'h31;
    #3 show("s4");
    release frc.t;
    #3 show("s5");
    x = 8'hfe;
    #10 show("s6");
    x = 8'h41;
    #10 show("s7");
    $finish;
  end
endmodule
