// Fixed arrays of 5000 elements of every value kind, which keep their
// elements on use, as module variables, class properties and automatic
// variables: element reads and writes, foreach, whole copies and
// comparisons, inside, ordering and locator methods, default:, rows, ref
// arguments, nonblocking writes to cells, rows and whole arrays, and event
// elements, each a distinct event.
`timescale 1ns / 1ns
class C;
    int v;
    function new(int x);
        v = x;
    endfunction
endclass
class Holder;
    string names [5000];
    int lists [5000][$];
    event ev [5000];
endclass
typedef struct {
    string n;
    int v;
} rec_t;
module tb;
    localparam int N = 5000;
    string s [N];
    string t [N];
    string w [2][N];
    C h [N];
    C nh [N];
    C ng [N];
    C nw [2][N];
    int q [N][$];
    int qq [N][$];
    byte d [N][];
    int aa [N][string];
    rec_t r [N];
    rec_t r2 [N];
    string sq [$];
    int qi [$];
    Holder o;

    task automatic set_ref(ref string x, input string v);
        x = v;
    endtask
    function automatic int count_nonempty(string a [N]);
        int n = 0;
        foreach (a[i]) if (a[i] != "") n++;
        return n;
    endfunction
    task automatic local_array();
        string ls [N];
        int lq [N][$];
        ls[N - 1] = "auto";
        lq[7].push_back(70);
        $display("local %s|%s| %0d %0d", ls[N - 1], ls[0], lq[7][0], lq[8].size());
    endtask

    initial #1 begin
        nh[4321] <= h[17];
        ng <= h;
        nw[1] <= h;
    end

    initial begin
        s[17] = "seventeen";
        s[4999] = "last";
        s[2048] = "middle";
        $display("s %s|%s|%s|%s| %0d %0d", s[17], s[2048], s[4999], s[0], $size(s),
                 count_nonempty(s));
        foreach (s[i]) if (s[i] != "") $display("s[%0d]=%s", i, s[i]);
        t = s;
        $display("eq=%b ne=%b", t == s, t != s);
        t[3000] = "x";
        $display("eq=%b ne=%b", t == s, t != s);
        t[3000] = "";
        $display("eq=%b", t == s);
        $display("in=%b %b", "middle" inside {s}, "none" inside {s});
        t = s;
        t.reverse();
        $display("rev %s|%s|%s|", t[0], t[4999 - 2048], t[4999 - 17]);
        t = s;
        t.sort();
        $display("sort %s|%s|%s|%s|", t[0], t[4996], t[4997], t[4999]);
        sq = s.find(x) with (x != "");
        $display("find=%p", sq);
        qi = s.find_index(x) with (x == "last");
        $display("find_index=%p", qi);
        sq = s.unique();
        $display("unique %0d", sq.size());
        t = '{default: "d"};
        $display("dflt %s|%s| %0d", t[0], t[4999], count_nonempty(t));
        w[1][9] = "row";
        w[0] = w[1];
        w[1] = s;
        $display("rows %s|%s|%s|", w[0][9], w[1][17], w[1][9]);
        set_ref(s[100], "ref");
        $display("ref %s", s[100]);
        h[17] = new(17);
        h[4000] = new(4000);
        $display("h %0d %0d %b", h[17].v, h[4000].v, h[18] == null);
        #2 $display("nba %0d %b %0d %0d %b", nh[4321].v, nh[17] == null, ng[4000].v,
                    nw[1][17].v, nw[0][17] == null);
        q[10].push_back(1);
        q[10].push_back(2);
        q[4500] = '{9};
        qq = q;
        $display("q %0d %0d %0d %b", q[10].size(), q[10][1], q[4500][0], qq == q);
        qq[4500][0] = 8;
        $display("q eq=%b", qq == q);
        d[33] = new[3];
        d[33][2] = 8'h7f;
        $display("d %0d %h %0d", d[33].size(), d[33][2], d[34].size());
        aa[4999]["key"] = 5;
        $display("aa %0d %0d %0d", aa[4999]["key"], aa[4999].num(), aa[0].num());
        r[1234].n = "rec";
        r[1234].v = 7;
        r2 = r;
        $display("r %s %0d %0d eq=%b", r[1234].n, r[1234].v, r[1].v, r2 == r);
        r2[0].v = 1;
        $display("r eq=%b", r2 == r);
        o = new;
        o.names[4998] = "member";
        o.lists[3].push_back(30);
        $display("o %s|%s| %0d %0d", o.names[4998], o.names[1], o.lists[3][0],
                 o.lists[4].size());
        fork
            begin
                @(o.ev[4321]);
                $display("woke %0t", $time);
            end
            #1 -> o.ev[4321];
        join
        $display("events %b %b", o.ev[1] == o.ev[2], o.ev[3] == o.ev[3]);
        local_array();
        $finish;
    end
endmodule
