// A 1,000,000-word memory written to a file, loaded with $readmemh into a
// larger memory and read in loops; the cells past the loaded range stay X.
`timescale 1ns / 1ns
module tb;
    localparam logic [31:0] N = 1000000;
    logic [31:0] src [0:N-1];
    logic [31:0] mem [0:1048575];
    logic [31:0] sum, mix;

    initial begin
        for (logic [31:0] i = 0; i < N; i++) src[i] = i * 32'h9e3779b1 ^ (i >> 5);
        $writememh("pages_million.hex", src);
        $readmemh("pages_million.hex", mem, 0, N - 1);
        sum = 0;
        mix = 0;
        for (logic [31:0] i = 0; i < N; i++) begin
            sum += mem[i];
            mix ^= mem[i] + i;
        end
        $display("sum %h mix %h", sum, mix);
        sum = 0;
        for (logic [31:0] j = 0; j <= (N - 1) / 977; j++) sum += mem[N - 1 - j * 977];
        $display("stride %h", sum);
        $display("cells %h %h %h %h", mem[0], mem[32767], mem[32768], mem[N - 1]);
        $display("unloaded %h %h", mem[N], mem[1048575]);
        $finish;
    end
endmodule
