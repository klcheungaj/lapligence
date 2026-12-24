// A queue or dynamic array that a run-time index selects in a fixed array
// inside a container element (`afq[k][i]` on `int afq[int][2][$]`, a cell
// of a record's member array): reads, element writes, methods, whole
// assignments, `foreach` and a task's `ref` formal, which binds the cell
// in place (IEEE 1800-2009 7.4, 7.10, 13.5.2).
`timescale 1ns/1ns
module tb;
  typedef struct { int id; int q[2][$]; } rec_t;
  int afq[int][2][$];
  int dfd[][3][];
  rec_t rq[$];
  int i, j, k, n;
  task automatic grow(ref int q[$], input int v);
    q.push_back(v);
    #1 q.push_back(v + 1);
  endtask
  initial begin
    k = 4;
    for (i = 0; i < 2; i++) begin
      afq[k][i].push_back(10 * i + 1);
      afq[k][i].push_back(10 * i + 2);
    end
    i = 1;
    $display("a %0d %0d %0d %p", afq[k][i].size(), afq[k][i][0], afq[k][i][$], afq[k][i]);
    afq[k][i][1] = 99;
    afq[k][i].insert(0, 7);
    $display("b %p %p", afq[k][0], afq[k][1]);
    i = 0;
    n = afq[k][i].pop_front();
    $display("c %0d %p", n, afq[k][i]);
    afq[k][i] = {1, 2, 3};
    afq[k][i].delete(1);
    $display("d %p %p", afq[k][0], afq[k][1]);
    afq[9][i].push_back(1);
    $display("e %0d %0d", afq.num(), afq[9][1].size());
    dfd = new[2];
    for (i = 0; i < 2; i++)
      for (j = 0; j < 3; j++) dfd[i][j] = new[i + j];
    i = 1;
    j = 2;
    dfd[i][j][0] = 5;
    $display("f %0d %p %0d", dfd[i][j].size(), dfd[i][j], dfd[0][j].size());
    rq.push_back('{id: 1, q: '{'{}, '{}}});
    i = 1;
    rq[0].q[i].push_back(3);
    rq[0].q[i].push_front(2);
    rq[0].q[0].push_back(8);
    $display("g %p %0d", rq[0].q[i], rq[0].q[0].size());
    foreach (afq[k][i]) $display("h %0d %0d", i, afq[k][i].size());
    i = 1;
    foreach (afq[k][i][j]) $display("i %0d %0d", j, afq[k][i][j]);
    i = 1;
    fork
      grow(rq[0].q[i], 40);
    join_none
    #0 $display("j %p", rq[0].q[1]);
    #2 $display("k %p", rq[0].q[1]);
    $finish;
  end
endmodule
