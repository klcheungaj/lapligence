// Blocking stores of 1 to 64 bits into bits, parts and indexed parts of
// variables and locals of 1 to 300 bits, at offsets inside, partly outside and
// wholly outside the target, and at X and Z offsets (IEEE 1800-2009 11.5.1;
// readme.md quotes the clause lines). Each instance runs in its own time slot,
// so the output order does not depend on the order of initial blocks.
module part_store #(
    parameter int W  = 8,
    parameter int ID = 0
) ();
  localparam logic [63:0] P = 64'h0123_4567_89ab_cdef;

  // The value of step `n` of a `k`-bit store: a rotated pattern, with an X
  // and a Z bit on odd steps.
  function automatic logic [63:0] pattern(input int n);
    logic [63:0] d;
    d = (P << (n % 64)) | (P >> (64 - n % 64));
    if (n % 2 == 1) begin
      d[n % 7]     = 1'bx;
      d[n % 5 + 1] = 1'bz;
    end
    return d;
  endfunction

  logic [31:0] xi;
  logic [31:0] zi;
  initial begin
    xi = 'x;
    zi = 'z;
  end

  if (W >= 8) begin : big
    // A local of the target's width written in parts (an automatic local,
    // which only stores).
    function automatic logic [W-1:0] local_parts(input int base);
      logic [W-1:0] b;
      b = '0;
      for (int j = -2; j <= W / 8 + 1; j++) b[base+j*8+:8] = 8'(unsigned'(j * 37 + 5));
      b[base-:3] = 3'b1x0;
      b[base]    = 1'bz;
      return b;
    endfunction

    // A combinational member's output written in a part at a run-time
    // offset.
    logic signed [31:0] csel;
    logic        [ 4:0] cval;
    logic        [W-1:0] c;
    always_comb begin
      c = '1;
      c[csel+:5] = cval;
    end

    logic [W-1:0] r;
    int sels[6] = '{-5, -2, 0, W / 3, W - 2, W};
    initial begin
      #(ID * 1000 + 1);
      r = local_parts(0);
      $display("W=%0d local base=0 %h", W, r);
      r = local_parts(W / 2 - 3);
      $display("W=%0d local base=%0d %h", W, W / 2 - 3, r);
      r = local_parts(W + 2);
      $display("W=%0d local base=%0d %h", W, W + 2, r);
      foreach (sels[s]) begin
        csel = sels[s];
        cval = 5'(unsigned'(s * 7)) ^ 5'b10x01;
        #1 $display("W=%0d comb sel=%0d %h", W, csel, c);
      end
      csel = signed'(xi);
      cval = 5'b11111;
      #1 $display("W=%0d comb sel=x %h", W, c);
    end
  end

  // Bit selects of a variable and of a two-state variable.
  logic [W-1:0] bv;
  bit   [W-1:0] bt;
  int           bits_changed;
  int           bitpos[7] = '{-1, 0, 1, W / 2, W - 1, W, W + 5};
  always @(bv) bits_changed++;
  initial begin
    int i;
    #(ID * 1000 + 99);
    bv = '0;
    bt = '1;
    #1;
    foreach (bitpos[p]) begin
      i = bitpos[p];
      bv[i] = p % 3 == 0 ? 1'b1 : p % 3 == 1 ? 1'bx : 1'bz;
      bt[i] = p % 2 == 0 ? 1'b0 : 1'bx;
    end
    bv[xi] = 1'b1;
    bv[zi] = 1'b1;
    bt[xi] = 1'b0;
    #1 $display("W=%0d bits %h %h changed=%0d", W, bv, bt, bits_changed);
  end

  for (genvar g = 0; g < 3; g++) begin : gk
    localparam int K = g == 0 ? 1 : g == 1 ? 5 : 64;
    if (K <= W) begin : on
      logic [W-1:0] up;
      logic [W-1:0] dn;
      bit   [W-1:0] two;
      logic [W+4:5] off;
      logic [0:W-1] asc;
      logic [W-1:0] mem [2];
      int           changed;
      always @(up or dn) changed++;
      task automatic store(input logic signed [31:0] i, input logic [K-1:0] d);
        up[i+:K] = d;
        dn[i-:K] = d;
        if (!$isunknown(i)) two[i+:K] = d;
        off[i+5+:K] = d;
        asc[i+:K] = d;
        mem[1][i+:K] = d;
      endtask
      initial begin
        int offs[11];
        longint li;
        logic [69:0] wi;
        offs = '{-K - 1, -K, -K + 1, -1, 0, 1, W / 2, W - K, W - K + 1, W - 1, W};
        #(ID * 1000 + 200 + g * 100);
        up  = '0;
        dn  = '0;
        two = '0;
        off = '0;
        asc = '0;
        mem[1] = '0;
        foreach (offs[n]) begin
          store(offs[n], K'(pattern(n + g)));
          #1 $display("W=%0d K=%0d off=%0d up=%h dn=%h changed=%0d", W, K, offs[n], up, dn,
                      changed);
        end
        if (W > 1) begin
          store(signed'(xi), '1);
          store(signed'(zi), '1);
        end
        #1 $display("W=%0d K=%0d off=xz up=%h dn=%h changed=%0d", W, K, up, dn, changed);
        $display("W=%0d K=%0d two=%h off=%h asc=%h mem=%h", W, K, two, off, asc, mem[1]);
        li = -longint'(K) + 2;
        up[li+:K] = '1;
        li = longint'(W) - 2;
        dn[li-:K] = '1;
        wi = 70'd2;
        up[wi+:K] = K'(5);
        #1 $display("W=%0d K=%0d wide up=%h dn=%h changed=%0d", W, K, up, dn, changed);
      end
    end
  end
endmodule

module tb;
  part_store #(.W(1), .ID(0)) w1 ();
  part_store #(.W(8), .ID(1)) w8 ();
  part_store #(.W(32), .ID(2)) w32 ();
  part_store #(.W(33), .ID(3)) w33 ();
  part_store #(.W(64), .ID(4)) w64 ();
  part_store #(.W(65), .ID(5)) w65 ();
  part_store #(.W(128), .ID(6)) w128 ();
  part_store #(.W(129), .ID(7)) w129 ();
  part_store #(.W(300), .ID(8)) w300 ();
  initial #9000 $finish;
endmodule
