// Records of the column form as queue, dynamic and associative elements:
// records whose members are all integral and records that hold a packed
// member array, with member arrays of N cells. N = 5000 keeps each member
// array of an element as one item stored on use; N = 20 (run with -G N=20)
// keeps one leaf per cell. Whole elements are created from module, static
// block and automatic records and from function results, read back into
// each, compared, printed with %p, searched, sorted, reversed, removed and
// copied with their containers.
`timescale 1ns / 1ns
module tb;
  parameter int N = 5000;
  typedef struct { int a; logic [7:0] m [N]; } rec_t;
  typedef struct { string s; real r; int a; logic [7:0] m [N]; } srec_t;
  typedef struct { logic [7:0] m [N]; int k; } inner_t;
  typedef struct { int a; inner_t in; } nrec_t;
  typedef struct { int a; bit [3:0] g [3][N]; } grec_t;
  typedef struct { int a; int v [N]; } irec_t;
  rec_t q [$];
  rec_t q2 [$];
  rec_t d [];
  rec_t aa [int];
  srec_t sq [$];
  nrec_t nq [$];
  grec_t gq [$];
  irec_t iq [$];
  grec_t gm;
  rec_t mr;
  srec_t smr;
  nrec_t nmr;

  function automatic rec_t make(int a);
    rec_t t;
    t.a = a;
    t.m[1] = a[7:0];
    t.m[N-1] = 8'hee;
    return t;
  endfunction

  function automatic int sum_ends(rec_t t);
    return t.a + int'(t.m[1]) + int'(t.m[N-1]);
  endfunction

  initial begin
    rec_t bl;
    nrec_t nbl;
    string txt;
    int found_index [$];
    rec_t found [$];
    int key;
    mr.a = 7;
    mr.m[3] = 8'h55;
    mr.m[N-1] = 8'haa;
    q.push_back(mr);
    q.push_back(make(9));
    q.push_front(make(3));
    bl.a = 4;
    bl.m[0] = 8'h04;
    q.insert(1, bl);
    q[2].m[10] = 8'h11;
    $display("q %0d: %0d %0d %0d %0d m %h %h %h %h", q.size(), q[0].a, q[1].a, q[2].a, q[3].a,
             q[1].m[0], q[2].m[3], q[2].m[10], q[3].m[N-1]);
    mr = q[3];
    bl = q[0];
    $display("read %0d %h %h %0d %h %0d", mr.a, mr.m[1], mr.m[N-1], bl.a, bl.m[1],
             sum_ends(q[3]));
    $display("compare %b %b %b %b", q[1] === q[1], q[1] === q[2], q[3] == q[3], q[0] != q[3]);
    q2 = q;
    q2[0].m[N-1] = 8'h01;
    $display("copy %0d %h %h", q2.size(), q[0].m[N-1], q2[0].m[N-1]);
    found_index = q.find_index with (item.a == 9);
    found = q.find with (item.m[N-1] == 8'hee);
    $display("find %p %0d %0d %0d", found_index, found.size(), found[0].a, found[1].a);
    q.sort with (item.a);
    $display("sort %0d %0d %0d %0d", q[0].a, q[1].a, q[2].a, q[3].a);
    q.reverse();
    $display("reverse %0d %h", q[0].a, q[0].m[N-1]);
    q.delete(0);
    mr = q.pop_back();
    $display("delete %0d %0d %0d", q.size(), q[0].a, mr.a);
    foreach (q[i]) $display("each %0d %0d %h", i, q[i].a, q[i].m[N-1]);
    q[0] = mr;
    $display("write %0d %h", q[0].a, q[0].m[N-1]);
    d = new[2];
    d[1] = make(5);
    d = new[3](d);
    d[2] = d[1];
    d[2].m[2] = 8'h22;
    $display("dyn %0d %0d %h %h %h %0d", d.size(), d[1].a, d[1].m[1], d[2].m[2], d[1].m[2],
             d[0].a);
    key = 0;
    aa[5] = make(6);
    aa[-1] = aa[5];
    aa[-1].a = -1;
    $display("assoc %0d %0d %0d %h", aa.num(), aa[-1].a, aa[5].a, aa[-1].m[1]);
    if (aa.first(key)) $display("first %0d %0d", key, aa[key].a);
    if (aa.next(key)) $display("next %0d %0d", key, aa[key].a);
    smr.s = "hello";
    smr.r = 1.5;
    smr.m[0] = 8'h01;
    smr.m[N-1] = 8'hfe;
    sq.push_back(smr);
    sq.push_back(sq[0]);
    sq[1].s = "world";
    sq[1].m[2] = 8'h02;
    smr = sq[1];
    $display("strings %s %s %0.1f %h %h %h %s %h", sq[0].s, sq[1].s, sq[1].r, sq[1].m[0],
             sq[1].m[2], sq[0].m[2], smr.s, smr.m[N-1]);
    $display("strings compare %b %b", sq[0] == sq[1], sq[1] != sq[0]);
    nbl.a = 1;
    nbl.in.k = 2;
    nbl.in.m[N-2] = 8'h77;
    nq.push_back(nbl);
    nq[0].in.m[1] = 8'h66;
    nmr = nq[0];
    nbl = nq[0];
    $display("nested %0d %0d %h %h %h", nmr.a, nmr.in.k, nmr.in.m[N-2], nmr.in.m[1], nbl.in.m[1]);
    iq.push_back('{a: 1, v: '{default: 0}});
    foreach (iq[0].v[i]) iq[0].v[i] = 15;
    txt = $sformatf("%p", iq[0]);
    $display("pattern %0d %s ... %s", txt.len() - 4 * N, txt.substr(0, 20),
             txt.substr(txt.len() - 12, txt.len() - 1));
    gm.a = 3;
    gm.g[2][N-1] = 4'h9;
    gq.push_back(gm);
    gq.push_back(gq[0]);
    gq[1].g[0][0] = 4'h5;
    $display("rows %0d %h %h %h %b", gq.size(), gq[1].g[2][N-1], gq[1].g[0][0], gq[0].g[0][0],
             gq[0] == gq[1]);
    $finish;
  end
endmodule
