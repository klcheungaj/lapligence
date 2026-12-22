// Assignment patterns of queues and dynamic arrays whose elements are
// containers of records: whole, nested and per-element patterns, pushes and
// keyed outer levels (IEEE 1800-2009 10.9, 7.10, 7.5, 7.9).
module tb;
    typedef struct {
        logic [7:0] a;
        int b;
    } rec_t;
    typedef struct {
        string s;
        logic [65:0] w;
    } wide_t;
    rec_t rq[$][$];
    rec_t rd[][$];
    rec_t ra[int][$];
    rec_t r3[$][$][$];
    wide_t wq[$][$];
    initial begin
        rq = '{'{'{8'h3, 4}}};
        $display("%0d %0d %0d %0d", rq.size(), rq[0].size(), rq[0][0].a, rq[0][0].b);
        rq = '{'{'{8'h5, 6}, '{8'h7, 8}}, '{'{8'h9, 10}}};
        $display("%0d %0d %0d %0d %0d", rq.size(), rq[0].size(), rq[1].size(), rq[0][1].a, rq[1][0].b);
        rq[1] = '{'{8'h11, 12}, '{8'h13, 14}};
        $display("%0d %0d %0d", rq[1].size(), rq[1][1].a, rq[1][1].b);
        rq[0][0] = '{8'h21, 22};
        $display("%0d %0d", rq[0][0].a, rq[0][0].b);
        rq.push_back('{'{8'h23, 24}});
        rq.push_front('{'{8'h25, 26}, '{8'h27, 28}});
        $display("%0d %0d %0d %0d", rq.size(), rq[0][1].b, rq[3][0].a, rq[3][0].b);
        rd = '{'{'{8'h31, 32}}, '{'{8'h33, 34}, '{8'h35, 36}}};
        $display("%0d %0d %0d %0d %0d", rd.size(), rd[0].size(), rd[1].size(), rd[0][0].b, rd[1][1].a);
        ra = '{5: '{'{8'h41, 42}}, 9: '{'{8'h43, 44}, '{8'h45, 46}}};
        $display("%0d %0d %0d %0d", ra.size(), ra[5].size(), ra[5][0].b, ra[9][1].a);
        r3 = '{'{'{'{8'h51, 52}}, '{'{8'h53, 54}, '{8'h55, 56}}}};
        $display("%0d %0d %0d %0d %0d", r3.size(), r3[0].size(), r3[0][1].size(), r3[0][0][0].b, r3[0][1][1].a);
        wq = '{'{'{"x", 66'h3_0000_0000_0000_0001}, '{"yz", 66'h2}}};
        $display("%0d %s %s %h", wq[0].size(), wq[0][0].s, wq[0][1].s, wq[0][0].w);
        $finish;
    end
endmodule
