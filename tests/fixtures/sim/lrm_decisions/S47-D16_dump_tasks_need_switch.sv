// Decision S47-D16 (user decision 2026-12-04): waveform dumping is off unless
// the run asks for it. Without llg's `--wave-tasks` (`waveform.tasks = true`)
// or `--wave <file>`, the design's $dumpfile, $dumpvars, $dumplimit,
// $dumpoff, $dumpon, $dumpall and $dumpflush do nothing: no S47-D16.vcd is
// written, the model is built without waveform support, and the first such
// call prints one note (SIM-024) naming the switch. The design's own output
// is the same either way; the task arguments are not evaluated.
//
// IEEE 1800-2009 21.7.1 (SystemVerilog-1800-2009.txt L37707-37710):
// "The steps involved in creating the 4-state VCD file are listed below and
// illustrated in Figure 21-1.
//  a) Insert the VCD system tasks in the SystemVerilog source file to define
//     the dump file name and to specify the variables to be dumped.
//  b) Run the simulation."
// 21.7.1.2 (L37767): "The $dumpvars task shall be used to list which
// variables to dump into the file specified by $dumpfile."
// The text names no tool option; like other compiled simulators, llg needs
// one before the tasks dump.
// Compare by hand: without the option no S47-D16.vcd exists after the run;
// with it the file holds v = 1 at time 0, 2 at time 1 and 3 at time 2.
`timescale 1ns/1ns
module tb;
  logic [3:0] v;
  initial begin
    v = 4'h1;
    $dumpfile("S47-D16.vcd");
    $dumpvars(0, tb);
    $dumplimit(100000);
    repeat (2) begin
      #1 v = v + 4'h1;
      $dumpoff;
      $dumpon;
      $dumpall;
      $dumpflush;
      $display("time %0d: v=%h", $time, v);
    end
    #1 $finish;
  end
endmodule
