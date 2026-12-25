// An automatic function that draws from the process stream keeps its locals
// in frame cells: $urandom and $urandom_range take values, so no address of a
// local crosses the call. The draws are masked or of an empty range, so the
// output does not depend on the stream.
module tb;
  function automatic int draws(input int n);
    int          sum;
    logic [99:0] wide;
    sum  = 0;
    wide = '0;
    for (int i = 0; i < n; i++) begin
      sum += int'($urandom_range(3, 3)) + int'($urandom & 32'd0);
      wide[i*8+:8] = 8'($urandom_range(unsigned'(i), unsigned'(i)));
    end
    sum += int'($urandom(n) & 32'd0);
    return sum + int'(wide[15:8]) + int'(wide[79:72]);
  endfunction

  initial begin
    $display("draws %0d %0d", draws(4), draws(10));
    $finish;
  end
endmodule
