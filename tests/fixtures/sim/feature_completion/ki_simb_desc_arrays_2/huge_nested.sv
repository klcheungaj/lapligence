// Every form of large_nested with 2^28 elements per array and a few written:
// storage allocated whole would need 10 GiB per string array and 2 GiB per
// event array, and the model stores only the written elements and the
// events waited on or triggered.
`timescale 1ns / 1ns
module tb;
    localparam int N = 1 << 28;
    typedef struct { int id; string s [N]; } rec_t;
    class C;
        rec_t r;
        int a [N];
        logic [7:0] b [N];
    endclass
    rec_t q [$];
    rec_t aa [int];
    string xs [$][N];
    int di [][N];
    string ds [][N];
    event ev [N];
    C c, e;

    task automatic locals();
        rec_t lr;
        event le [N];
        lr.s[N-1] = "auto";
        ->le[N-1];
        $display("auto %s [%s] %0d %0d", lr.s[N-1], lr.s[0], le[N-1].triggered, le[0].triggered);
    endtask

    initial begin
        rec_t t;
        t.s[N-1] = "z";
        q.push_back(t);
        q.push_back(t);
        q[1].s[5] = "b";
        $display("queue %0d %s %s [%s]", q.size(), q[0].s[N-1], q[1].s[5], q[0].s[5]);
        aa[5].s[3] = "x";
        aa[9] = aa[5];
        aa[9].s[4] = "y";
        $display("assoc %0d %s %s [%s]", aa.size(), aa[9].s[3], aa[9].s[4], aa[5].s[4]);
        di = new[2];
        di[1][N-1] = 7;
        di[0] = di[1];
        di[0][0] = 1;
        ds = new[1];
        ds[0][N-1] = "e";
        xs.push_back(ds[0]);
        $display("elements %0d %0d %0d %0d [%s]", di[0][N-1], di[0][0], di[1][0], xs.size(), xs[0][N-1]);
        c = new;
        e = new;
        c.r = t;
        c.a[N-1] = -2;
        c.b[N-1] = 8'h5a;
        e.a = c.a;
        e.b = c.b;
        $display("class %s %0d %0d %h %h %b", c.r.s[N-1], c.a[N-1], e.a[N-1], e.b[N-1], e.b[0],
                 c.a == e.a);
        fork
            begin
                @(ev[N-1]);
                $display("woke at %0t", $time);
            end
            #1 ->ev[N-1];
        join
        locals();
        $finish;
    end
endmodule
