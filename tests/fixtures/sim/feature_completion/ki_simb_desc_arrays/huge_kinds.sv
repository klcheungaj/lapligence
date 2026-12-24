// Fixed arrays of 2^32 strings, queues, dynamic arrays, associative arrays
// and records of strings, of 2^28 class handles, a class property and an
// automatic array of 2^31 - 1 strings (the most a VPI frame numbers), each
// with a few cells written: reads, writes, whole copies and comparisons,
// inside, a row copy of 2^30 elements, a ref argument and a nonblocking
// write. Unwritten cells read the element default and cost no memory.
`timescale 1ns / 1ns
class C;
    int v;
    function new(int x);
        v = x;
    endfunction
endclass
class Holder;
    string names [2147483647];
endclass
typedef struct {
    string n;
    string m;
} rec_t;
module tb;
    string s [4][1 << 30];
    string t [4][1 << 30];
    C h [2][1 << 27];
    int q [4][1 << 30][$];
    byte d [4][1 << 30][];
    int aa [4][1 << 30][string];
    rec_t r [4][1 << 30];
    string ns [4][1 << 30];
    Holder o;

    task automatic set_ref(ref string x, input string v);
        x = v;
    endtask
    task automatic local_array();
        string ls [2147483647];
        ls[2147483646] = "auto";
        $display("local %s|%s|", ls[2147483646], ls[0]);
    endtask

    initial #1 begin
        ns[2][77] <= "nba";
    end

    initial begin
        o = new;
        s[0][5] = "five";
        s[3][(1 << 30) - 1] = "last";
        $display("s %s|%s|%s| size %0d %0d", s[0][5], s[3][(1 << 30) - 1], s[1][9], $size(s),
                 $size(s, 2));
        t = s;
        $display("eq %b ne %b", t == s, t != s);
        t[2][100] = "x";
        $display("eq %b", t == s);
        $display("in %b %b", "last" inside {s}, "nope" inside {s});
        t[1] = s[3];
        $display("row %s|%s|", t[1][(1 << 30) - 1], t[1][5]);
        set_ref(s[2][3], "ref");
        $display("ref %s", s[2][3]);
        h[1][7] = new(7);
        $display("h %0d %b", h[1][7].v, h[0][0] == null);
        q[2][9].push_back(3);
        q[2][9].push_back(4);
        $display("q %0d %0d %0d", q[2][9].size(), q[2][9][1], q[0][0].size());
        d[3][1] = new[2];
        d[3][1][1] = 8'h5a;
        $display("d %0d %h %0d", d[3][1].size(), d[3][1][1], d[0][1].size());
        aa[1][2]["k"] = 11;
        $display("aa %0d %0d %0d", aa[1][2]["k"], aa[1][2].num(), aa[1][3].num());
        r[0][1].n = "rec";
        r[0][1].m = "m";
        $display("r %s %s %s|", r[0][1].n, r[0][1].m, r[2][2].m);
        o.names[2147483646] = "member";
        $display("o %s|%s|", o.names[2147483646], o.names[2]);
        local_array();
        #2 $display("nba %s|%s|", ns[2][77], ns[2][78]);
        $finish;
    end
endmodule
