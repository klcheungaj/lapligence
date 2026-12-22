// A task that names a nested associative element only in a constant query
// of a fixed level below it (`$size(v[1][7])`) stages an alias it does not
// read; the generated C stays free of warnings (IEEE 1800-2009 20.7).
module tb;
    logic [15:0] v[2][int][2];
    task automatic show;
        $display("%0d", $size(v[1][7]));
    endtask
    initial begin
        v[1][7][0] = 16'h1;
        show();
        $display("%0d %0d", $size(v[0][3]), v[1].num());
        $finish;
    end
endmodule
