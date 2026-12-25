// A queue member below a cell of a 20-cell member array of a class record
// property as the `ref` actual of a task rejects at the member: the task may
// wait while it changes the array, and the alias would publish the changes
// only when the task returns.
`timescale 1ns/1ns
typedef struct { int q[$]; int v; } e_t;
typedef struct { e_t big[20]; int n; } m_t;
class holder_c;
  m_t m;
endclass
module tb;
  holder_c h;
  task automatic grow(ref int r[$]);
    r.push_back(1);
    #1 r.push_back(2);
  endtask
  initial begin
    h = new;
    grow(h.m.big[19].q);
    $display("%p", h.m.big[19].q);
  end
endmodule
