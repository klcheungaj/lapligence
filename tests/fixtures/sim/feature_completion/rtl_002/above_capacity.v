// Resource boundary independent of packed element width: a net array is
// allocated whole when the model starts.
module tb;
    wire memory [0:16777216];
    initial $finish(0);
endmodule
