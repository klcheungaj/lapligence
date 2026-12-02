`timescale 1ns / 1ns
// Continuous assignment targets and operands select through constant
// expressions the frontend folds: constant system functions ($clog2, $bits,
// $size, $high), a constant function call, an enumeration constant and a
// genvar. Each is a constant bit- or part-select (IEEE 1800-2009 10.2
// Table 10-1; 11.2.1 constant expressions), and the selects of one target
// are disjoint. This copy of constant_selects.sv drives p[3] and q through an
// assignment pattern target (10.9) instead of a concatenation, with the
// same values.
module tb;
    localparam int W = 16;
    typedef enum logic [2:0] {E0, E1, E2, E3} e_t;
    typedef logic [1:0][3:0] pair_t;
    function automatic int next(input int k);
        return k + 1;
    endfunction
    logic [W-1:0] v;
    wire [W-1:0] n;
    logic [7:0] arr[4];
    logic [3:0] p[4];
    logic [3:0] q;
    logic [7:0] x = 8'h5a;
    pair_t pair = pair_t'(8'h3c);
    logic [3:0] low, mid;

    assign v[$clog2(W) - 1:0] = x[3:0];
    assign v[$bits(x) - 1 -: $clog2(W)] = x[7:4];
    assign v[$size(arr) * 2 +: 2] = x[1:0];
    assign v[next(9)] = x[2];
    assign v[int'(E3) + 8] = x[3];
    for (genvar g = 0; g < 4; g++) begin : gen
        assign v[12 + g] = x[g + 4];
    end
    assign n[$clog2(W) - 1:0] = x[$clog2(W) - 1:0];
    assign n[$high(arr) + 1 +: 4] = x[$bits(x) - 1 -: 4];
    assign n[W - 1:$clog2(W) * 2] = 8'b1001_0110;
    assign arr[$clog2(W) - 2] = x;
    assign '{p[$clog2(W) - 1], q} = pair;
    assign low = x[$clog2(W) - 1:0];
    assign mid = x[$clog2(W) + 1 -: $clog2(W)];

    initial begin
        #1 $display("v=%b n=%b", v, n);
        $display("arr[2]=%h p[3]=%h q=%h low=%b mid=%b", arr[2], p[3], q, low, mid);
        $finish;
    end
endmodule
