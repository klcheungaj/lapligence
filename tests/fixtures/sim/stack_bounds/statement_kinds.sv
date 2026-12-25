// Generated C stack frames must not grow with the number of statement sites
// of a body (IEEE 1800-2009 13.4, 13.3): each site's scalars (a conditional
// chain's state, run-time indices and their validity, select plans, array
// cell addresses, conditions, case matches, real and string temporaries,
// formatter arguments) reuse pooled variables. Each line between the site
// markers is one site; the frame test repeats them cyclically into bodies of
// 10, 100 and 1000 sites, as a function and as a task that suspends. The
// task's real site reads no real array: a coroutine frame declares a real
// cell's address per site (`owned/pooled.rs`). The last calls run the exact
// paths (X and Z bits in the input).
module tb;
    function automatic logic [31:0] helper(input logic [31:0] p, input logic q);
        return p + q;
    endfunction

    function automatic logic [31:0] body_10(input logic [31:0] x, input logic [31:0] n);
        logic [31:0] a, b, m;
        logic [95:0] w;
        logic [31:0] arr [0:15];
        logic [31:0] arr2 [0:3][0:7];
        logic [95:0] warr [0:7];
        real r;
        real ra [0:3];
        string s;
        a = x; b = x + 32'd1; m = n; w = {x, ~x, x ^ 32'h5a5a5a5a}; r = 1.0; s = "ab";
        for (int i = 0; i < 16; i++) arr[i] = x + i;
        for (int i = 0; i < 4; i++) for (int j = 0; j < 8; j++) arr2[i][j] = i * j;
        for (int i = 0; i < 8; i++) warr[i] = {3{x + i}};
        for (int i = 0; i < 4; i++) ra[i] = i * 0.5;
        // sites begin
        a = m[0] ? a : m[1] ? b : m[2] ? a + b : b - a; b = (a == b) ? m : (b > m) ? a ^ m : (m != 32'd3) ? w[63:32] : b;
        w = m[0] ? w : m[1] ? {a, b, m} : ~w; w = (a == 32'd5) ? w : w ^ {a, b, m};
        a = a + arr[m[3:0]]; arr[b[3:0]] = a ^ b; m = m + 32'd1;
        arr2[m[1:0]][a[2:0]] = b; b = b + arr2[a[1:0]][m[2:0]];
        w[m[6:0]] = a[0]; w[m[5:0] +: 8] = b[7:0]; w[a[6:0] +: 2] = w[b[6:0] +: 2]; m = m + 32'd3;
        if (a[m[4:0]]) a = a + 1; else if (b[2] && !m[1]) b = b - a; else m = m ^ a; if (w > {a, b, m}) a = a + 1;
        casez (m[3:0]) 4'b1???: a = a + b; 4'b01??: b = b ^ a; default: m = m + 1; endcase a = a + (m inside {32'd1, 32'd5, [32'd8:32'd12]});
        w = w + {a, b, m}; w = w ^ (w >> m[4:0]); a = helper(a, b[m[1:0]]);
        r = r * 0.5 + a[7:0]; ra[m[1:0]] = r; r = r + ra[b[1:0]]; a = a + $rtoi(r) % 7; if (r > 300.0) r = r - 200.0;
        warr[m[2:0]] = w; w = w ^ warr[a[2:0]]; s = {s.substr(0, 1), $sformatf("%0d", a[3:0])}; a = a + s.len();
        // sites end
        return a ^ b ^ m ^ w[31:0] ^ w[95:64] ^ arr[3] ^ arr2[1][2] ^ warr[5][40:9] ^ $rtoi(r) ^ s.len();
    endfunction

    // The sites with a suspension before and after them: a coroutine.
    task automatic task_10(input logic [31:0] x, input logic [31:0] n, output logic [31:0] o);
        logic [31:0] a, b, m;
        logic [95:0] w;
        logic [31:0] arr [0:15];
        logic [31:0] arr2 [0:3][0:7];
        logic [95:0] warr [0:7];
        real r;
        real ra [0:3];
        string s;
        a = x; b = x + 32'd1; m = n; w = {x, ~x, x ^ 32'h5a5a5a5a}; r = 1.0; s = "ab";
        for (int i = 0; i < 16; i++) arr[i] = x + i;
        for (int i = 0; i < 4; i++) for (int j = 0; j < 8; j++) arr2[i][j] = i * j;
        for (int i = 0; i < 8; i++) warr[i] = {3{x + i}};
        for (int i = 0; i < 4; i++) ra[i] = i * 0.5;
        #1;
        // sites begin
        a = m[0] ? a : m[1] ? b : m[2] ? a + b : b - a; b = (a == b) ? m : (b > m) ? a ^ m : (m != 32'd3) ? w[63:32] : b;
        w = m[0] ? w : m[1] ? {a, b, m} : ~w; w = (a == 32'd5) ? w : w ^ {a, b, m};
        a = a + arr[m[3:0]]; arr[b[3:0]] = a ^ b; m = m + 32'd1;
        arr2[m[1:0]][a[2:0]] = b; b = b + arr2[a[1:0]][m[2:0]];
        w[m[6:0]] = a[0]; w[m[5:0] +: 8] = b[7:0]; w[a[6:0] +: 2] = w[b[6:0] +: 2]; m = m + 32'd3;
        if (a[m[4:0]]) a = a + 1; else if (b[2] && !m[1]) b = b - a; else m = m ^ a; if (w > {a, b, m}) a = a + 1;
        casez (m[3:0]) 4'b1???: a = a + b; 4'b01??: b = b ^ a; default: m = m + 1; endcase a = a + (m inside {32'd1, 32'd5, [32'd8:32'd12]});
        w = w + {a, b, m}; w = w ^ (w >> m[4:0]); a = helper(a, b[m[1:0]]);
        r = r * 0.5 + a[7:0]; r = r + 0.25 * b[3:0]; a = a + $rtoi(r) % 7; if (r > 300.0) r = r - 200.0;
        warr[m[2:0]] = w; w = w ^ warr[a[2:0]]; s = {s.substr(0, 1), $sformatf("%0d", a[3:0])}; a = a + s.len();
        // sites end
        #1;
        o = a ^ b ^ m ^ w[31:0] ^ w[95:64] ^ arr[3] ^ arr2[1][2] ^ warr[5][40:9] ^ $rtoi(r) ^ s.len();
    endtask

    logic [31:0] o1, o2;
    initial begin
        $display("body=%h", body_10(32'd12345, 32'd7));
        $display("body_xz=%h", body_10(32'h1234_x0z5, 32'd7));
        task_10(32'd54321, 32'd2, o1);
        $display("task=%h", o1);
        task_10(32'h00x0_12z4, 32'd5, o2);
        $display("task_xz=%h", o2);
        $finish(0);
    end
endmodule
