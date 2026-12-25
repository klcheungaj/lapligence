// Such queues as `ref` actuals of a function and of a task that waits, and
// at invalid cell and element indices (SV 13.5.2, 7.4.6).
typedef struct { int q[$]; int v; } e_t;
typedef struct { e_t big[20]; int n; } m_t;
module tb;
  m_t arr[2];
  int k, j, s1, s2;
  task automatic tk(ref int r[$]);
    r.push_back(91);
    #1 r.push_back(92);
  endtask
  function automatic int sum(ref int r[$]);
    sum = 0;
    foreach (r[i]) sum += r[i];
  endfunction
  initial begin
    k = 1; j = 4;
    arr[1].big[4].q = '{1, 2, 3};
    s1 = sum(arr[1].big[4].q);
    s2 = sum(arr[k].big[j].q);
    $display("s %0d %0d", s1, s2);
    arr[1].big[k + 30].q.push_back(9);
    arr[k + 4].big[1].q.push_back(9);
    $display("o %p %0d %0d %0d", arr[1].big[k + 30].q, arr[k + 4].big[1].q.size(),
             arr[1].big[1].q.size(), arr[0].big[1].q.size());
    fork
      tk(arr[1].big[8].q);
    join_none
    #2 $display("t %p", arr[1].big[8].q);
  end
endmodule
