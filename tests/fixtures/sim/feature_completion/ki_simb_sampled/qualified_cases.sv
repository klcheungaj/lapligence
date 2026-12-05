`timescale 1ns/1ps
// unique, unique0 and priority case, casez and casex statements whose items
// are known constants: known, X and Z selectors, no match, several matching
// items, an item naming one value twice, and items that suspend on a delay,
// in a task and in a process.
module tb;
  logic [2:0] sel;
  int trace = 0;

  task automatic classify(input logic [2:0] v);
    unique case (v)
      3'd0: $display("%0t unique zero %b", $time, v);
      3'd1, 3'd1: $display("%0t unique one %b", $time, v);
      3'd2: begin
        #1 $display("%0t unique two after delay %b", $time, v);
      end
      3'd5: $display("%0t unique five %b", $time, v);
      3'd5: $display("%0t unique five again %b", $time, v);
      3'd6, 3'd7: $display("%0t unique six or seven %b", $time, v);
    endcase
    unique0 casez (v)
      3'd3: $display("%0t unique0 three %b", $time, v);
      3'd4: begin
        #2 $display("%0t unique0 four after delay %b", $time, v);
      end
      3'd7: $display("%0t unique0 seven %b", $time, v);
    endcase
    priority casex (v)
      3'd1: $display("%0t priority one %b", $time, v);
      3'd6: $display("%0t priority six %b", $time, v);
      3'd1: $display("%0t priority one again %b", $time, v);
      default: $display("%0t priority default %b", $time, v);
    endcase
  endtask

  initial begin
    for (int k = 0; k < 8; k++) begin
      classify(3'(k));
      #5;
    end
    classify(3'b0x1);
    #5 classify(3'b1z1);
    #5 classify(3'bz10);
    #5 classify(3'bxxx);
    #5 classify(3'bzzz);
    #5;
    $display("%0t trace %0d", $time, trace);
    $finish;
  end

  always @(sel) begin
    priority case (sel)
      3'd1: trace = trace + 1;
      3'd2: begin
        #1 trace = trace + 10;
      end
      3'd4: trace = trace + 100;
    endcase
  end

  initial begin
    #2 sel = 3'd1;
    #10 sel = 3'd2;
    #10 sel = 3'd4;
    #10 sel = 3'd3;
  end
endmodule
