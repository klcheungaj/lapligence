`timescale 1ns/1ps
// Sampled reads of unpacked array cells: a run-time index under $sampled and
// $past, an index that changes in the same time step, and the bodies of
// functions in sampled value function arguments that reduce or search a
// whole array.
module tb;
  logic clk = 1'b0;
  logic [7:0] mem [0:3] = '{8'd0, 8'd1, 8'd2, 8'd3};
  logic [7:0] grid [0:1][0:2] = '{'{8'd0, 8'd1, 8'd2}, '{8'd10, 8'd11, 8'd12}};
  logic [1:0] idx = 2'd0;
  int past_pass = 0, past_fail = 0, sum_pass = 0, sum_fail = 0;
  int has_hits = 0, grid_pass = 0, grid_fail = 0;

  always #5 clk = ~clk;

  always @(posedge clk) begin
    mem[idx] <= mem[idx] + 8'd5;
    grid[idx[0]][idx % 2'd3] <= grid[idx[0]][idx % 2'd3] + 8'd1;
    idx <= idx + 2'd1;
  end

  // The actual changes at every clock, so every sample evaluates the call.
  function automatic logic [9:0] total(input logic [1:0] k);
    return mem.sum() with (10'(item)) + 10'(k) - 10'(k);
  endfunction
  function automatic logic has(input logic [7:0] v);
    return v inside {mem};
  endfunction
  function automatic logic [7:0] row_sum(input logic [1:0] r);
    logic [7:0] s = 8'd0;
    for (int c = 0; c < 3; c++) s += grid[r[0]][c];
    return s;
  endfunction

  a_past: assert property (@(posedge clk) $past(mem[idx]) + 8'd5 == mem[idx - 2'd1] || idx == 2'd0)
    past_pass++; else past_fail++;
  a_sum: assert property (@(posedge clk) $past(total(idx), 1) + 10'd5 == $sampled(total(idx)) || $isunknown($past(total(idx))))
    sum_pass++; else sum_fail++;
  c_has: cover property (@(posedge clk) $sampled(has(8'd5 + 8'(idx))) && idx[0]) has_hits++;
  a_grid: assert property (@(posedge clk) $past(row_sum(idx)) <= $sampled(row_sum(idx)) + 8'd3)
    grid_pass++; else grid_fail++;

  initial begin
    @(posedge clk);
    #1;
    $display("t=%0t sampled mem[idx]=%0d now=%0d idx=%0d total=%0d", $time, $sampled(mem[idx]), mem[idx], idx, $sampled(total(idx)));
    repeat (3) @(posedge clk);
    $display("t=%0t at edge sampled mem[idx]=%0d now=%0d total=%0d has=%0d", $time, $sampled(mem[idx]), mem[idx], $sampled(total(idx)), $sampled(has(mem[idx])));
    #200;
    $display("past %0d/%0d sum %0d/%0d has %0d grid %0d/%0d", past_pass, past_fail, sum_pass, sum_fail, has_hits, grid_pass, grid_fail);
    $display("mem %0d %0d %0d %0d grid %0d %0d %0d %0d %0d %0d", mem[0], mem[1], mem[2], mem[3], grid[0][0], grid[0][1], grid[0][2], grid[1][0], grid[1][1], grid[1][2]);
    $finish;
  end
endmodule
