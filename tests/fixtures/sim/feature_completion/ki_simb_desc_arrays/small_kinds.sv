// Fixed arrays of strings, class handles, queues, dynamic and associative
// arrays and records through every consumer of a whole array or a cell:
// element reads and writes, foreach, whole copies and comparisons, inside,
// array methods, patterns and default:, rows, ref arguments, nonblocking
// writes and %p. The same source runs with the elements dense and stored on
// use.
`timescale 1ns / 1ns
class C;
    int v;
    function new(int x);
        v = x;
    endfunction
endclass
typedef struct {
    string n;
    int v;
} rec_t;
module tb;
    string s [6];
    string t [6];
    string m [2][3];
    C h [4];
    C g [4];
    int q [3][$];
    int qq [3][$];
    byte d [3][];
    int aa [3][string];
    rec_t r [4];
    rec_t r2 [4];
    string sq [$];
    C nh [4];
    C ng [4];
    C nm [2][2];

    task automatic set_ref(ref string x, input string v);
        x = v;
    endtask
    task automatic app_ref(ref int x [$], input int v);
        x.push_back(v);
    endtask
    function automatic int count_nonempty(string a [6]);
        int n = 0;
        foreach (a[i]) if (a[i] != "") n++;
        return n;
    endfunction

    initial #1 begin
        nh[3] <= h[1];
        ng <= h;
        nm[1] <= h[2:3];
    end

    initial begin
        s[1] = "one";
        s[4] = "four";
        $display("s=%p", s);
        foreach (s[i]) if (s[i] != "") $display("s[%0d]=%s", i, s[i]);
        $display("size=%0d nonempty=%0d", $size(s), count_nonempty(s));
        t = s;
        $display("eq=%b ne=%b", t == s, t != s);
        t[0] = "zero";
        $display("eq=%b ne=%b t=%p", t == s, t != s, t);
        t = s;
        $display("eq after copy=%b", t == s);
        $display("in=%b %b", "four" inside {s}, "five" inside {s});
        t = s;
        t.reverse();
        $display("rev=%p", t);
        t = s;
        t.sort();
        $display("sort=%p", t);
        t = s;
        t.rsort();
        $display("rsort=%p", t);
        sq = s.find(x) with (x != "");
        $display("find=%p", sq);
        sq = s.unique();
        $display("unique=%p", sq);
        begin
            int qi [$];
            qi = s.find_index(x) with (x == "four");
            $display("find_index=%p", qi);
        end
        t = '{default: "d"};
        $display("dflt=%p", t);
        t = '{0: "a", 5: "f", default: ""};
        $display("pat=%p", t);
        t = '{"p0", "p1", "p2", "p3", "p4", "p5"};
        $display("pos=%p", t);
        m[1][2] = "x";
        m[0] = m[1];
        $display("m=%s|%s|%s|%s", m[0][0], m[0][2], m[1][1], m[1][2]);
        m[1] = '{"a", "b", "c"};
        $display("m=%s|%s|%s|%s", m[0][2], m[1][0], m[1][1], m[1][2]);
        set_ref(s[2], "two");
        $display("ref s[2]=%s", s[2]);
        app_ref(q[1], 7);
        app_ref(q[1], 8);
        $display("ref q=%p", q);
        h[1] = new(11);
        h[3] = new(33);
        #2 $display("nba %0d %b %0d %0d %b", nh[3].v, nh[0] == null, ng[3].v, nm[1][1].v,
                    nm[1][0] == null);
        g = h;
        $display("h eq=%b null0=%b v3=%0d", g == h, h[0] == null, g[3].v);
        g[0] = h[1];
        $display("h eq=%b", g == h);
        foreach (h[i]) if (h[i] != null) $display("h[%0d].v=%0d", i, h[i].v);
        q[0].push_back(5);
        q[2] = '{1, 2, 3};
        qq = q;
        $display("q=%p qq=%p eq=%b", q, qq, q == qq);
        q[2].delete(1);
        $display("q=%p eq=%b", q, q == qq);
        d[1] = new[2];
        d[1][0] = 8'h12;
        d[2] = '{8'h1, 8'h2, 8'h3};
        $display("d=%p sizes=%0d %0d %0d", d, d[0].size(), d[1].size(), d[2].size());
        aa[0]["k"] = 9;
        aa[2]["z"] = 1;
        aa[2]["a"] = 2;
        $display("aa=%p n=%0d %0d", aa, aa[0].num(), aa[1].num());
        r[2].n = "rec";
        r[2].v = 5;
        r[0].v = 1;
        r2 = r;
        $display("r=%p eq=%b", r, r2 == r);
        r2[3].n = "x";
        $display("eq=%b", r2 == r);
        $finish;
    end
endmodule
