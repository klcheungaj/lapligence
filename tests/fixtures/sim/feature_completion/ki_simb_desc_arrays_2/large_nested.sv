// Fixed arrays nested in values: string arrays that are record members of
// queue and associative elements, of a class property and of an automatic
// record; integral and 4-state arrays that are class properties; module and
// automatic event arrays, through element reads and writes, whole copies,
// equality, reductions, locator and ordering methods, event waits, aliases,
// null, triggered and ref event formals. N = 5000 stores the elements on use
// (large_nested), N = 16 keeps them dense (small_nested).
`timescale 1ns / 1ns
module tb;
    localparam int N = 5000;
    typedef struct { int id; string s [N]; } rec_t;
    class C;
        rec_t r;
        int a [N];
        logic [7:0] b [N];
        function int total();
            return a.sum();
        endfunction
    endclass
    rec_t q [$];
    rec_t aa [int];
    event ev [N];
    event other;
    int hits;
    C c, e;

    function automatic int filled(rec_t x);
        int n = 0;
        foreach (x.s[i]) if (x.s[i] != "") n++;
        return n;
    endfunction

    task automatic fire(ref event x);
        #1 ->x;
    endtask

    task automatic waiter(int i);
        @(ev[i]);
        hits++;
        $display("woke %0d at %0t", i, $time);
    endtask

    task automatic locals();
        rec_t lr, lc;
        event le [N];
        lr.s[2] = "two";
        lr.s[N-1] = "last";
        lc = lr;
        lc.s[3] = "three";
        $display("auto %s %s [%s] %0d %0d", lc.s[2], lc.s[N-1], lr.s[3], filled(lc), filled(lr));
        ->le[N-1];
        $display("auto event %0d %0d", le[N-1].triggered, le[0].triggered);
    endtask

    initial begin
        rec_t t;
        int idx [$];
        t.id = 1;
        t.s[5] = "a";
        t.s[N-1] = "z";
        q.push_back(t);
        q.push_back(t);
        q[1].s[5] = "b";
        $display("queue %0d %s %s %s [%s] %0d", q.size(), q[0].s[5], q[1].s[5], q[1].s[N-1],
                 q[0].s[7], filled(q[0]));
        q[1].s[5] = "a";
        t = q.pop_front();
        $display("queue pop %0d %s %s filled %0d", q.size(), t.s[5], q[0].s[5], filled(q[0]));
        aa[5].s[3] = "x";
        aa[9] = aa[5];
        aa[9].s[4] = "y";
        $display("assoc %0d %s %s [%s] %0d", aa.size(), aa[9].s[3], aa[9].s[4], aa[5].s[4],
                 filled(aa[9]));
        c = new;
        e = new;
        c.r = t;
        c.a[3] = 4;
        c.a[N-1] = -2;
        c.b[N-1] = 8'h5a;
        c.b[1] = 8'h0f;
        $display("class %s %0d %0d %0d %h %h %h", c.r.s[N-1], c.a[3], c.a[4], c.a[N-1], c.b[N-1],
                 c.b[1], c.b[2]);
        $display("class sum %0d eq %b", c.total(), c.a == e.a);
        e.a = c.a;
        e.b = c.b;
        $display("class copy %b %0d %h", c.a == e.a, e.a[N-1], e.b[N-1]);
        idx = c.b.find_index with (item == 8'h5a);
        $display("class find %p", idx);
        c.b.reverse();
        $display("class reverse %h %h xor %h or %h", c.b[0], c.b[N-2], c.b.xor(), c.b.or());
        fork
            waiter(7);
            waiter(N-1);
            begin
                #1 ->ev[7];
                #1 ->ev[N-1];
            end
        join
        fork
            begin
                @(ev[3] or ev[N-2]);
                $display("ref woke at %0t", $time);
            end
            fire(ev[N-2]);
        join
        ev[5] = other;
        fork
            begin
                @(other);
                $display("alias woke at %0t", $time);
            end
            begin
                #1 ->ev[5];
            end
        join
        $display("events hits %0d same %0d diff %0d trig %0d", hits, ev[5] == other, ev[6] == other,
                 ev[5].triggered);
        ev[9] = null;
        $display("null %0d", ev[9] == null);
        locals();
        $finish;
    end
endmodule
