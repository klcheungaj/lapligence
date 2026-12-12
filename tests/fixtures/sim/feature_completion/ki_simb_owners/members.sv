`timescale 1ns/1ns
// Combinational members whose bodies register no owner, call a function
// that registers its own, or register one themselves.
module tb;
  logic [7:0] a;
  logic [7:0] b;
  logic [127:0] wide_in;
  logic [7:0] narrow_sum;
  logic [127:0] wide_out;
  logic [7:0] ones;
  logic [7:0] text_len;
  logic [127:0] rotated;
  logic [127:0] widened;

  // A wide local and a string local: the function ends what it registers.
  function automatic logic [127:0] mix(input logic [127:0] x, input logic [7:0] k);
    logic [127:0] acc;
    string s;
    acc = x ^ {16{k}};
    s = $sformatf("%0d", k);
    return acc + 128'(s.len());
  endfunction

  // A wide local only: a combinational member may call it.
  function automatic logic [127:0] widen(input logic [127:0] x, input logic [7:0] k);
    logic [127:0] acc;
    acc = x ^ {16{k}};
    return acc + 128'd1;
  endfunction

  function automatic logic [7:0] count_ones(input logic [7:0] x);
    logic [7:0] n;
    n = 0;
    for (int i = 0; i < 8; i++) n = n + {7'd0, x[i]};
    return n;
  endfunction

  assign narrow_sum = a + b;
  assign wide_out = mix(wide_in, a);
  assign widened = widen(wide_in, b);
  always_comb ones = count_ones(a ^ b);

  always_comb begin : text
    automatic string t;
    t = $sformatf("%0d-%0d", a, b);
    text_len = 8'(t.len());
  end

  always_comb begin : rotate
    automatic logic [127:0] tmp;
    tmp = {wide_in[63:0], wide_in[127:64]};
    rotated = tmp + {120'd0, b};
  end

  task automatic show;
    $display("sum=%0d ones=%0d len=%0d wide=%h rot=%h widened=%h", narrow_sum, ones,
             text_len, wide_out, rotated, widened);
  endtask

  initial begin
    a = 8'd3;
    b = 8'd250;
    wide_in = {64'hdead_beef_0123_4567, 64'h89ab_cdef_fedc_ba98};
    #1 show();
    a = 8'd200;
    b = 8'd17;
    #1 show();
    wide_in = ~wide_in;
    #1 show();
    a = 8'd0;
    b = 8'd0;
    wide_in = '0;
    #1 show();
    $finish;
  end
endmodule
