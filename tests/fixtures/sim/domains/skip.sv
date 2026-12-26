// Clock domain members whose turns are mostly idle, each reading storage
// that another kind of writer changes now and then, next to members that a
// hidden input or another writer keeps running every turn.
module stage (
    input bit clk,
    input logic [7:0] d,
    output logic [7:0] q
);
  logic [7:0] t;
  always @(posedge clk) begin
    t = d + 8'd1;
    q <= t;
  end
endmodule

module tb;
  bit clk;
  logic [7:0] a = 0, b = 0, bus = 0, w = 0, cnt = 0;
  logic en = 0, f = 0;
  logic [7:0] mem[0:1];
  int idx = 1;
  real r = 0.0;

  // A continuous assignment, a net with two drivers and a gate.
  wire [7:0] sum = a + b;
  tri [7:0] shared;
  assign shared = en ? a : 8'bz;
  assign shared = en ? 8'bz : b;
  wire gate_out;
  and g (gate_out, a[0], en);

  logic [7:0] q_sum, q_net, q_bus, q_real, q_en, q_call, q_pipe, q_acc;
  logic q_gate;
  logic [7:0] s1_q, s2_q, s3_q, s4_q;
  stage s1 (clk, a, s1_q);
  stage s2 (clk, s1_q, s2_q);
  stage s3 (clk, s2_q, s3_q);
  stage s4 (clk, s3_q, s4_q);

  function automatic logic [7:0] twice(input logic [7:0] v);
    return v << 1;
  endfunction

  // A memory a member writes and another reads, which a continuous
  // assignment also reads; a small and a large one a member writes that
  // nothing else reads at a run-time index; a function reading an array; an
  // array a whole-array assignment rewrites; and one a task's output argument
  // fills.
  logic we = 0;
  logic [7:0] ram[0:3], fifo[0:3], big[0:64], rom[0:1], filled[0:1];
  logic [1:0] wa = 0, ra = 0;
  logic [7:0] q_ram = 0, q_fifo = 0, q_big = 0, q_pick = 0, q_rom = 0, q_filled = 0;
  wire [7:0] ram_seen = ram[ra];
  function automatic logic [7:0] pick(input int k);
    return mem[k] ^ 8'hff;
  endfunction
  task automatic fill(output logic [7:0] cells[0:1], input logic [7:0] base);
    cells[0] = base;
    cells[1] = base + 8'd1;
  endtask
  always @(posedge clk) if (we) ram[wa] <= a;
  always @(posedge clk) q_ram <= ram[ra];
  always @(posedge clk) if (we) fifo[wa] <= b;
  always @(posedge clk) q_fifo <= fifo[ra];
  always @(posedge clk) if (we) big[wa] <= b + 8'd1;
  always @(posedge clk) q_big <= big[ra];
  always @(posedge clk) q_pick <= pick(idx);
  always @(posedge clk) q_rom <= rom[idx];
  always @(posedge clk) q_filled <= filled[idx];

  always @(posedge clk) q_sum <= sum;
  always @(posedge clk) q_net <= shared;
  always @(posedge clk) q_gate <= gate_out;
  // The upper bits of `bus` change at every cycle.
  always @(posedge clk) q_bus <= bus[3:0];
  always @(posedge clk) q_real <= $rtoi(r * 2.0);
  always @(posedge clk) if (en) q_en <= b;
  always @(posedge clk) q_call <= twice(a);
  always @(posedge clk) q_pipe <= q_sum;
  always @(posedge clk) begin : accumulate
    logic [7:0] acc;
    acc = b + 8'd2;
    q_acc <= acc;
  end
  always @(posedge clk) cnt <= cnt + 8'd1;

  // A time read, a sampled value, a print, a forced input and a target the
  // testbench also updates.
  logic late = 0, past_en = 0, forced_q = 0;
  logic [7:0] q_arr = 0;
  always @(posedge clk) if ($time > 700) late <= 1;
  always @(posedge clk) past_en <= $past(en);
  always @(posedge clk) if (a == 8'd3 && en) $display("a is 3 with en");
  always @(posedge clk) forced_q <= f;
  always @(posedge clk) q_arr <= mem[idx];
  always @(posedge clk) w <= 8'd5;

  initial begin
    mem[0] = 8'h11;
    mem[1] = 8'h22;
    rom = '{8'h01, 8'h02};
    fill(filled, 8'h30);
    for (int k = 0; k < 4; k++) begin
      ram[k] = 8'h0;
      fifo[k] = 8'h0;
      big[k] = 8'h0;
    end
    for (int i = 1; i <= 100; i++) begin
      case (i)
        10: a = 8'd3;
        15: we = 1;
        16: we = 0;
        20: b = 8'd7;
        25: begin ra = 2'd0; wa = 2'd2; end
        30: en = 1;
        40: en = 0;
        45: r = 2.75;
        50: a = 8'd9;
        52: we = 1;
        53: we = 0;
        55: force f = 1;
        58: ra = 2'd2;
        60: b = 8'd1;
        65: release f;
        70: bus[3:0] = 4'ha;
        75: mem[1] = 8'h55;
        78: rom = '{8'h03, 8'h04};
        80: a = 8'd4;
        88: fill(filled, 8'h40);
        default: ;
      endcase
      bus[7:4] = bus[7:4] + 4'd1;
      #5;
      // Updated before the edge in its time step: the member's update of
      // `w` comes after this one and is the one that stays.
      if (i == 85) w <= 8'd0;
      clk = 1;
      #5 clk = 0;
      if (i % 5 == 0)
        $display("%0d: sum=%0d net=%0d gate=%0d bus=%0d real=%0d en=%0d call=%0d pipe=%0d acc=%0d cnt=%0d stage=%0d late=%0d past=%0d forced=%0d arr=%0h w=%0d ram=%0h seen=%0h fifo=%0h big=%0h pick=%0h rom=%0h filled=%0h",
                 i, q_sum, q_net, q_gate, q_bus, q_real, q_en, q_call, q_pipe, q_acc, cnt, s4_q,
                 late, past_en, forced_q, q_arr, w, q_ram, ram_seen, q_fifo, q_big, q_pick, q_rom, q_filled);
    end
    $finish;
  end
endmodule
