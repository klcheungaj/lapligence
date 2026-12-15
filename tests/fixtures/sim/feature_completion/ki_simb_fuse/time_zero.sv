`timescale 1ns/1ns
// Groups of continuous assignments at time 0: an initial procedure writes
// their inputs before and after the assignments start, another reads their
// outputs in the same time slot, and waiters see them change. Every member
// evaluates alone until the first Active queue of the run is empty, so time 0
// runs as it does without groups.

// t is read by y alone; y's assignment is declared before t's.
module late(input logic [7:0] x, output logic [7:0] y);
  logic [7:0] t;
  assign y = t + 8'd3;
  assign t = x ^ 8'h0f;
endmodule

// u is read twice by w.
module twice(input logic [7:0] x, input logic [7:0] z, output logic [7:0] w);
  logic [7:0] u;
  assign u = x + z;
  assign w = u ^ (u << 1);
endmodule

module tb;
  logic [7:0] x, z;
  wire [7:0] y, w;

  // An initial procedure declared before the instances writes x.
  initial begin
    x = 8'h21;
    $display("%0t first: y %h w %h", $time, y, w);
    #1 x = 8'h30;
    #2 x = 8'h31;
  end

  late lt(.x(x), .y(y));
  twice tw(.x(x), .z(z), .w(w));

  always @(y) $display("%0t y %h", $time, y);
  always @(w) $display("%0t w %h", $time, w);

  // One declared after them writes z and reads the outputs.
  initial begin
    $display("%0t second: y %h w %h", $time, y, w);
    z = 8'h05;
    $display("%0t second after z: y %h w %h", $time, y, w);
    #0 $display("%0t second after #0: y %h w %h", $time, y, w);
    z = 8'h06;
    $display("%0t second after z again: y %h w %h", $time, y, w);
    #2 $display("%0t later: y %h w %h", $time, y, w);
    #2 $finish;
  end
endmodule
