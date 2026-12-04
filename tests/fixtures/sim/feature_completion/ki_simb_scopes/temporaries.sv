// simb-scopes: wide expression temporaries (more than 64 bits, so their
// payloads are heap-owned) in frames that return early, suspend, wait on a
// wide condition, are killed, call one another recursively, feed NBAs with
// and without delay, evaluate assertions and $past, and reach $finish.
`timescale 1ns/1ns
module tb;
  logic clk = 0;
  logic [99:0] a = 100'h1;
  logic [99:0] b = 100'h3;
  logic [99:0] acc = 0;
  logic [99:0] late = 0;
  logic [127:0] table_w [4];
  int fails;

  always #1 clk = ~clk;

  function automatic logic [99:0] mix(input logic [99:0] x, input int n);
    for (int i = 0; i < n; i++) begin
      if (((x >> 90) ^ 100'(unsigned'(i))) == 100'h5) return (x * 100'd3) ^ (x << 7);
      x = (x << 3) + (x >> 2) + 100'(unsigned'(i));
    end
    return x ^ (x >> 50);
  endfunction

  function automatic logic [99:0] deep(input logic [99:0] x, input int depth);
    if (depth == 0) return x + 100'd1;
    return deep(x * 100'd5, depth - 1) ^ (x << depth);
  endfunction

  function automatic logic [127:0] pick(input int stop);
    logic [127:0] best;
    best = '0;
    foreach (table_w[i]) begin
      if ((table_w[i] ^ best) > 128'h10 && i == stop) break;
      best = best + (table_w[i] >> i);
    end
    return best;
  endfunction

  task automatic stepper(input logic [99:0] seed, input int n, output logic [99:0] r);
    r = seed;
    for (int i = 0; i < n; i++) begin
      r = (r + (b << i)) ^ (r >> 1);
      @(posedge clk);
      if ((r & 100'hF) == 100'h0) begin
        r = r + mix(r, 3);
        return;
      end
    end
    r = r - (a * b);
  endtask

  task automatic waiter(input string name, input logic [99:0] limit);
    wait ((acc + (b << 80)) > limit);
    $display("%s saw %h at %0t", name, acc + (b << 80), $time);
  endtask

  // The condition is evaluated through temporaries on every clock.
  assert property (@(posedge clk) (a + b) != 100'h0 && (a ^ $past(a + b)) != 100'hBAD)
  else fails++;

  always @(posedge clk) begin
    acc <= acc + (b << 60) + (a * b);
    late <= #1 (acc ^ (a << 70)) + 100'h7;
  end

  initial begin
    logic [99:0] r;
    table_w[0] = 128'h11;
    table_w[1] = {64'h1, 64'h22};
    table_w[2] = 128'h3 << 100;
    table_w[3] = 128'h44;
    $display("mix %h", mix(100'h3 << 88, 9));
    $display("mix %h", mix(100'h123456789, 6));
    $display("deep %h", deep(100'h3 << 60, 6));
    $display("pick %h %h", pick(2), pick(9));
    stepper(a + (b << 70), 5, r);
    $display("stepper %h at %0t", r, $time);
    @(negedge clk);
    b = 100'h2;
    stepper(r ^ (b << 90), 7, r);
    $display("stepper %h at %0t", r, $time);
    fork
      waiter("w1", acc + (b << 80) + (b << 62));
      begin
        wait ((late + (a << 90)) == 100'h0);
        $display("never");
      end
    join_any
    disable fork;
    $display("late %h at %0t", late, $time);
    repeat (40) r = r + deep(r, 2);
    $display("repeat %h", r);
    @(posedge clk);
    $display("fails %0d", fails);
    $display("acc %h", acc + (a * b) + {late[49:0], late[99:50]});
    $finish;
  end
endmodule
