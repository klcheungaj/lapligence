// Writes through the alias of a queue nested in a cell of a 20-cell member
// array are stores into the record: waits on a class record property (also
// in a method and at a run-time cell index), a task `ref` formal bound to the
// cell, a push through a whole-record `ref` formal, an event control on an
// element, waits on a static subroutine record, and a cell index out of
// range (SV 9.4.3, 13.5.2, 7.4.6).
`timescale 1ns/1ns
typedef struct { int q[$]; int v; } e_t;
typedef struct { e_t big[20]; int n; } m_t;
class holder_c;
  m_t m;
  task automatic wait_three(); wait (m.big[19].q.size() == 3); $display("%0t c method sees %p", $time, m.big[19].q); endtask
endclass
module tb;
  holder_c h;
  int k;
  task automatic watch_cell(ref e_t e); #4 $display("%0t e cell ref sees %p", $time, e.q); e.q.push_back(50); endtask
  task automatic push_ref(ref m_t r); #1 r.big[19].q.push_back(60); endtask
  task static ts();
    m_t r;
    fork
      begin wait (r.big[2].q.size() == 2); $display("%0t k static wait sees %p", $time, r.big[2].q); end
      begin k = 2; wait (r.big[k].q.sum() == 10); $display("%0t l static wait sees %p", $time, r.big[k].q); end
      begin #1 r.big[2].q.push_back(10); #1 r.big[2].q.push_back(20); end
    join
  endtask
  initial begin
    h = new;
    fork
      begin wait (h.m.big[19].q.size() == 1); $display("%0t a wait sees %p", $time, h.m.big[19].q); end
      begin k = 19; wait (h.m.big[k].q.size() == 2); $display("%0t b wait sees %p", $time, h.m.big[k].q); end
      h.wait_three();
      watch_cell(h.m.big[19]);
      begin
        #1 h.m.big[19].q.push_back(10);
        #1 h.m.big[19].q.push_back(20);
        #1 h.m.big[19].q.push_back(30);
      end
    join
    #1 $display("%0t f after cell ref %p", $time, h.m.big[19].q);
    fork
      begin wait (h.m.big[19].q.size() == 5); $display("%0t g wait sees ref push %p", $time, h.m.big[19].q); end
      push_ref(h.m);
    join
    fork
      begin @(h.m.big[19].q[0]); $display("%0t j event sees %0d", $time, h.m.big[19].q[0]); end
      #1 h.m.big[19].q[0] = 99;
    join
    ts();
    k = 25;
    h.m.big[k].q.push_back(1);
    $display("%0t m %0d %0d %0d", $time, h.m.big[k].q.size(), h.m.big[k].q[0], h.m.big[19].q.size());
    $finish;
  end
endmodule
