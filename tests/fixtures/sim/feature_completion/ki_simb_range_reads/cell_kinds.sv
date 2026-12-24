// Reads of cells that pending ranges cover (row patterns, a whole-array
// `default:` pattern, a row copy, a copy of a whole array with ranges, a
// byte-reversing stream into an array) in expressions, operands, `foreach` bodies, selects,
// `inside` and event controls, for cells of several kinds, each array above
// the dense limit. Writes after such reads still change only their cell.
`timescale 1ns / 1ns
module tb;
    typedef struct packed { logic [3:0] tag; bit [11:0] count; } pair_t;
    typedef enum logic [1:0] { IDLE, RUN, DONE } state_t;
    int          m  [8][1024];
    int          c  [8][1024];
    logic [99:0] w  [4][2048];
    bit   [7:0]  b  [8192];
    byte         sb [16][512];
    pair_t       p  [4][2048];
    state_t      st [4][2048];
    logic [64:0] q  [8192];
    int          words [8192];
    int          rw [8192];
    int          n  [2][4096];
    longint      s;
    int          x;
    initial #3 n[1] <= '{default: 44};
    initial begin
        for (int k = 0; k < 8; k += 1) m[k] = '{default: k * 10 + 1};
        $display("m %0d %0d %0d", m[0][0], m[3][1023], m[7][500]);
        x = m[2][3] + m[5][6];
        $display("add %0d eq %b %b", x, m[2][1] == m[2][900], m[2][1] == m[3][1]);
        s = 64'sd0;
        foreach (m[i, j]) s += longint'(m[i][j]);
        $display("foreach %0d", s);
        m[6] = m[1];
        m[1] = '{default: 99};
        $display("row copy %0d %0d", m[6][9], m[1][9]);
        m[0][5] = m[0][5] + 1;
        $display("write %0d %0d %0d", m[0][4], m[0][5], m[0][6]);
        c = m;
        c[4][2] = 5;
        $display("copy %0d %0d %0d %0d", c[4][2], c[4][3], m[4][2], c[6][1000]);
        $display("inside %b %b", m[3][4] inside {31, 32}, m[3][4] inside {[0:30]});
        w = '{default: 100'hx};
        w[1] = '{default: {4'b10x1, 96'h5}};
        $display("wide %b %h %b %b", w[0][5][3:0], w[1][7][95:0], w[1][7][99:96], w[1][2047][1:0]);
        b = '{default: 8'ha5};
        b[100] = 8'h01;
        s = 64'sd0;
        foreach (b[i]) s += longint'(b[i]);
        $display("bits %h %h sum %0d", b[99], b[100], s);
        sb[3] = '{default: -8'sd3};
        x = sb[3][10] * 2;
        $display("signed %0d %0d", x, sb[4][0]);
        p[2] = '{default: pair_t'{tag: 4'hc, count: 12'd77}};
        $display("struct %h %0d %h", p[2][9].tag, p[2][9].count, p[1][9]);
        st[1] = '{default: RUN};
        $display("enum %s %s", st[1][5].name(), st[0][5].name());
        q = '{default: 65'h1_0000_0000_0000_0003};
        $display("wide65 %h %b", q[42], q[42][64]);
        words = '{default: 32'h01020304};
        words[1] = int'(32'haabbccdd);
        rw = {<< 8 {words}};
        $display("stream %h %h %h %h", rw[0], rw[1], rw[8190], rw[8191]);
        fork
            begin
                @(m[5][9]);
                $display("changed %0d at %0t", m[5][9], $time);
            end
        join_none
        #2 m[5] = '{default: 55};
        #1 $display("before nba %0d", n[1][100]);
        #1 $display("after nba %0d %0d %0d", n[1][100], n[1][4095], n[0][7]);
        $finish;
    end
endmodule
