// An element of a member array of 16 or more cells, which a subroutine
// record holds in its own slot, that holds a queue member is read whole only
// as the actual of a `ref` formal; a copy rejects at its location. The member
// itself is used in place (`ki_simb_defects_11`).
module tb;
  typedef struct { string s; int n; int q[$]; } el_t;
  typedef struct { el_t e[16]; int k; } rec_t;
  task automatic body();
    rec_t t;
    el_t v;
    t.e[1].q.push_back(4);
    v = t.e[1];
    $display("%0d", v.q[0]);
  endtask
  initial body();
endmodule
