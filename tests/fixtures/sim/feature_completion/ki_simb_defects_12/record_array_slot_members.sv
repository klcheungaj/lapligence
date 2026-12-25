// Queues in cells of record member arrays of 16 or more cells, below
// elements of module fixed, queue, associative and dynamic arrays of
// records and of a class property array: methods, element selects, whole
// copies, `foreach`, a waiter and element copies (SV 7.4, 7.10).
typedef struct { int q[$]; int v; } e_t;
typedef struct { e_t big[20]; int n; } m_t;
typedef struct { e_t big[4][5]; int n; } m2_t;
typedef struct { e_t sm[3]; int n; } s_t;
class c;
  m_t ca[2];
endclass
module tb;
  m_t arr[2];
  m_t qa[$];
  m_t aa[string];
  m_t da[];
  m_t m0, m1;
  m2_t arr2[2];
  s_t qs[$];
  s_t s0;
  c h;
  int k, j, x;
  int t[$];
  initial begin
    wait (arr[1].big[7].q.size() == 2);
    $display("w %0d %p", $time, arr[1].big[7].q);
  end
  initial begin
    k = 1; j = 4;
    arr[1].big[4].q = '{1, 2}; arr[1].big[4].q[0] = 3;
    $display("1 %p %0d %0d", arr[1].big[4].q, arr[1].big[4].q[1], arr[1].big[4].q.size());
    arr[k].big[j + 1].q.push_back(2); arr[k].big[j + 1].q.push_front(3);
    $display("2 %p %p %0d", arr[1].big[5].q, arr[0].big[5].q, arr[k].big[j + 1].q[1]);
    t = arr[1].big[4].q; arr[0].big[3].q = arr[1].big[4].q;
    $display("3 %p %p", t, arr[0].big[3].q);
    arr[1].big[6].q = '{6, 7, 8}; arr[1].big[6].q.delete(1); x = arr[1].big[6].q.pop_front();
    $display("4 %0d %p", x, arr[1].big[6].q);
    x = 0;
    foreach (arr[1].big[4].q[i]) x += arr[1].big[4].q[i];
    $display("5 %0d", x);
    qa.push_back(m0); qa[0].big[4].q.push_back(7); qa[0].big[k].q.push_back(8);
    $display("6 %p %p", qa[0].big[4].q, qa[0].big[1].q);
    aa["x"] = m0; aa["x"].big[4].q.push_back(10);
    $display("7 %p %0d", aa["x"].big[4].q, aa.num());
    da = new[2]; da[1].big[19].q.push_back(11); da[k].big[j].q = '{12};
    $display("8 %p %p", da[1].big[19].q, da[1].big[4].q);
    arr2[1].big[2][3].q.push_back(13); arr2[k].big[j - 2][j].q.push_back(14);
    $display("9 %p %p", arr2[1].big[2][3].q, arr2[1].big[2][4].q);
    h = new; h.ca[1].big[4].q.push_back(15); h.ca[k].big[j].q.push_back(16);
    $display("10 %p", h.ca[1].big[4].q);
    m1 = arr[1]; arr[0] = arr[1]; arr[1].big[4].q.push_back(17);
    $display("11 %p %p %p", m1.big[4].q, arr[0].big[4].q, arr[1].big[4].q);
    qs.push_back(s0); qs[0].sm[1].q.push_back(18); qs[0].sm[k + 1].q = '{19};
    $display("12 %0d %p %0d", qs[0].sm[1].q[0], qs[0].sm[2].q, qs[0].sm[k + 1].q[0]);
    #3 arr[1].big[7].q.push_back(1);
    #1 arr[k].big[j + 3].q.push_back(2);
    #1 $display("done");
  end
endmodule
