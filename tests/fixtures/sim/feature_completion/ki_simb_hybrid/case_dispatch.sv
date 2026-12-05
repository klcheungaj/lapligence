// llg-test-fixture: tests/fixtures/sim/feature_completion/ki_simb_hybrid/case_dispatch.sv
// Case statements whose items are constants: a lookup table, items naming
// one value twice, several values per item, a default between items, X and
// Z selectors of case, casez and casex, signed, 1-bit and 64-bit selectors,
// a computed selector, `break` and `continue` in items of a case in a loop,
// and an item that waits.
`timescale 1ns / 1ns
module tb;
    logic [6:0] address;
    logic [31:0] data;

    function automatic logic [31:0] table7(input logic [6:0] a);
        logic [31:0] v;
        case (a)
            7'd0: v = 32'h3f7e03f8;
            7'd1: v = 32'h3f7a232d;
            7'd2: v = 32'h3f76603e;
            7'd5: v = 32'h3f72b9d6;
            7'd63: v = 32'h3f008081;
            7'd127: v = 32'h00000001;
            default: v = 32'd0;
        endcase
        return v;
    endfunction

    function automatic int first_wins(input logic [3:0] s);
        int r;
        r = -1;
        case (s)
            4'd1, 4'd2: r = 12;
            default: r = 99;
            4'd2: r = 2;
            4'd3, 4'd1, 4'd4: r = 34;
        endcase
        return r;
    endfunction

    function automatic int kinds(input logic [3:0] s);
        int r;
        r = 0;
        case (s)
            4'b0000: r = r + 1;
            4'b1010: r = r + 2;
            default: ;
        endcase
        casez (s)
            4'b0000: r = r + 10;
            4'b1010: r = r + 20;
            default: ;
        endcase
        casex (s)
            4'b0000: r = r + 100;
            4'b1010: r = r + 200;
            default: ;
        endcase
        return r;
    endfunction

    function automatic int narrow_and_wide(input logic signed [3:0] s, input logic b,
                                           input logic [63:0] w);
        int r;
        r = 0;
        case (s)
            -4'sd1: r = 1;
            4'sd7: r = 7;
            -4'sd8: r = 8;
            default: ;
        endcase
        case (b)
            1'b1: r = r + 10;
            1'b0: r = r + 20;
            default: ;
        endcase
        case (w)
            64'hffff_ffff_ffff_ffff: r = r + 100;
            64'h8000_0000_0000_0000: r = r + 200;
            64'd0: r = r + 300;
            default: ;
        endcase
        return r;
    endfunction

    function automatic int computed(input logic [3:0] a, input logic [3:0] b);
        case (a + b)
            4'd0: return 0;
            4'd15: return 15;
            4'd7: return 7;
            default: return -1;
        endcase
    endfunction

    task automatic loop_items(output int trace);
        trace = 0;
        for (int unsigned i = 0; i < 8; i++) begin
            case (3'(i))
                3'd1: continue;
                3'd5: break;
                3'd2, 3'd3: trace = trace * 10 + 2;
                default: trace = trace * 10 + 9;
            endcase
            trace = trace * 10 + 1;
        end
    endtask

    task automatic waiting_item(input logic [1:0] s);
        case (s)
            2'd0: $display("wait none at %0t", $time);
            2'd1: begin
                #3;
                $display("waited at %0t", $time);
            end
            default: $display("wait default at %0t", $time);
        endcase
    endtask

    int loop_trace;
    logic [6:0] probes [8] = '{7'd0, 7'd1, 7'd2, 7'd3, 7'd5, 7'd63, 7'd64, 7'd127};
    initial begin
        foreach (probes[i]) begin
            address = probes[i];
            data = table7(address);
            $display("table %0d %h", address, data);
        end
        $display("table x %h z %h last %h", table7(7'bx), table7(7'b000_000z), table7(7'd127));
        $display("first %0d %0d %0d %0d %0d", first_wins(4'd1), first_wins(4'd2),
                 first_wins(4'd3), first_wins(4'd4), first_wins(4'd9));
        $display("kinds %0d %0d %0d %0d %0d %0d", kinds(4'b0000), kinds(4'b1010),
                 kinds(4'b10z0), kinds(4'b1x10), kinds(4'bzzzz), kinds(4'b0110));
        $display("widths %0d %0d %0d %0d %0d", narrow_and_wide(-4'sd1, 1'b1, '1),
                 narrow_and_wide(4'sd7, 1'b0, 64'h8000_0000_0000_0000),
                 narrow_and_wide(-4'sd8, 1'bx, 64'd0), narrow_and_wide(4'sd3, 1'bz, 64'd5),
                 narrow_and_wide(4'bx001, 1'b1, 64'hx));
        $display("computed %0d %0d %0d %0d", computed(4'd3, 4'd4), computed(4'd8, 4'd8),
                 computed(4'd15, 4'd0), computed(4'bx, 4'd0));
        loop_items(loop_trace);
        $display("loop %0d", loop_trace);
        waiting_item(2'd1);
        waiting_item(2'd0);
        waiting_item(2'bx1);
        $finish(0);
    end
endmodule
