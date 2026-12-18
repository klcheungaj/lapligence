// Concatenations whose parts are narrow operands extended to a wide part:
// each part is extended to its own width first, a signed operand by its
// sign bit (IEEE 1800-2009 6.24.1, 10.7, 11.4.12), with X and Z
// entering and leaving the narrow operands.
module tb;
    typedef logic signed [64:0] s65_t;
    typedef logic [64:0] u65_t;
    typedef logic signed [99:0] s100_t;
    typedef struct packed {
        logic signed [64:0] hi;
        logic [64:0] lo;
    } pair_t;
    logic signed [7:0] n;
    logic [7:0] u;
    logic [129:0] r;
    logic [199:0] q;
    pair_t p;
    initial begin
        n = -8'sd8;
        u = 8'ha5;
        r = {s65_t'(n), u65_t'(u)};
        q = {s100_t'(n), s100_t'(u)};
        p = '{hi: s65_t'(n), lo: u65_t'(u)};
        $display("r=%h q=%h p=%h", r, q, p);
        n = 8'sd3;
        r = {s65_t'(n), u65_t'(u)};
        q = {s100_t'(n), s100_t'(u)};
        p = '{hi: s65_t'(n), lo: u65_t'(u)};
        $display("r=%h q=%h p=%h", r, q, p);
        n = 8'b1x0z_0001;
        r = {s65_t'(n), u65_t'(u)};
        q = {s100_t'(n), s100_t'(u)};
        $display("r=%h q=%h", r, q);
        n = -8'sd1;
        u = 8'hz0;
        r = {s65_t'(n), u65_t'(u)};
        $display("r=%h", r);
        u = 8'h01;
        r = {s65_t'(n), u65_t'(u)};
        q = {s100_t'(n), s100_t'(u)};
        p = '{hi: s65_t'(n), lo: u65_t'(u)};
        $display("r=%h q=%h p=%h", r, q, p);
        if (r != {{57{1'b1}}, 8'hff, 57'd0, 8'h01}) $display("r mismatch");
        if (p != r) $display("p mismatch");
        $finish;
    end
endmodule
