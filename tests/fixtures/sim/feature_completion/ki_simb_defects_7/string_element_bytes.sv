// Byte selects of strings that are elements of queues, dynamic and
// associative arrays, at depth 2 and 3, of fixed arrays of strings and of
// string member arrays: reads, writes, a missing key, a position past the
// end and a zero byte (IEEE 1800-2009 6.16, 7.8.6, 7.10.1).
module tb;
    typedef struct {
        string s[2];
        int k;
    } r_t;
    string sa[$];
    string sd[int];
    string sq[$][$];
    string sf[2][$];
    string fs[3];
    string f2[2][2];
    string ss[string][$];
    r_t r;
    r_t rq[$];
    int i;
    byte b;
    initial begin
        sa = '{"abc", "def", "ghi"};
        i = 1;
        b = sa[2][i];
        $display("%s %c %c", sa[2], b, sa[2][0]);
        sa[2][i] = "X";
        sa[1][0] = 8'h5a;
        $display("%s %s", sa[1], sa[2]);
        sd[4] = "hello";
        $display("%c", sd[4][i]);
        sd[4][4] = "O";
        $display("%s", sd[4]);
        sq = '{'{"one", "two"}};
        $display("%c", sq[0][1][2]);
        sq[0][1][0] = "T";
        $display("%s", sq[0][1]);
        sf[1].push_back("xyz");
        $display("%c", sf[1][0][i]);
        sf[1][0][2] = "Z";
        $display("%s", sf[1][0]);
        $display("%0d", sa[2][7]);
        // A missing key, a position at and past a queue's size, a zero byte,
        // an index past the string's end.
        sd[9][0] = "a";
        $display("sd %0d %0d %0d", sd.num(), sd.exists(9), sd[9].len());
        sa = '{"abc"};
        sa[1][0] = "q";
        $display("sa %0d", sa.size());
        sa[0][1] = 8'h0;
        sa[0][7] = "z";
        $display("sa %s %0d", sa[0], sa[0].len());
        sq.delete();
        sq[0][0][0] = "k";
        $display("sq %0d %0d", sq.size(), sq[0].size());
        fs[1] = "abc";
        f2[1][0] = "xyz";
        r.s[1] = "mno";
        fs[1][0] = "X";
        f2[1][0][i] = "Y";
        r.s[1][2] = "Z";
        r.s[i][0] = "M";
        $display("%s %s %s %c %c %c", fs[1], f2[1][0], r.s[1], fs[1][i], f2[1][0][2], r.s[i][1]);
        ss["p"] = '{"pq", "rs"};
        ss["p"][1][0] = "R";
        $display("%s %c", ss["p"][1], ss["p"][0][i]);
        rq.push_back(r);
        rq[0].s[0] = "uvw";
        rq[0].s[0][1] = "V";
        rq[0].s[i][2] = "N";
        $display("%s %s %c %c", rq[0].s[0], rq[0].s[1], rq[0].s[i][0], rq[0].s[0][2]);
        $finish;
    end
endmodule
