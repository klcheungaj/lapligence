// A value stored without notification (vpi_put_value_array with
// vpiPropagateOff) changes bits that a process reads; a later ordinary
// write of other bits of the element notifies its fanout, and the process,
// whose bits differ from those it last read, runs. The processes reading
// bits that stayed the same stand on both sides of it.
module tb;
  logic [7:0] mem [0:8191];
  always_comb if ($time > 0) $display("%0d comb mem[5][2:1]=%b", $time, mem[5][2:1]);
  always_comb if ($time > 0) $display("%0d comb mem[5][7:4]=%h", $time, mem[5][7:4]);
  always_comb if ($time > 0) $display("%0d comb mem[5][3:2]=%b", $time, mem[5][3:2]);
  initial begin
    mem[5] = 8'h00;
    #1 $quiet_put;
    #1 $display("2 mem[5]=%h", mem[5]);
    mem[5][0] = 1'b1;
    #1 $display("3 mem[5]=%h", mem[5]);
    $finish;
  end
endmodule
