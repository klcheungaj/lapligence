// An element of a member array of 16 or more cells, which a subroutine
// record holds in its own slot, that holds a queue member is read whole only
// as the actual of a `ref` formal, a whole operand of an assignment or of an
// equality, or a value a display task prints at once (`ki_simb_defects_15`);
// as the actual of an input formal it rejects at its location. The member
// itself is used in place (`ki_simb_defects_11`), and an assignment copies
// it (`ki_simb_defects_13`).
module tb;
  typedef struct { string s; int n; int q[$]; } el_t;
  typedef struct { el_t e[16]; int k; } rec_t;
  function automatic int count(el_t x);
    return x.q.size();
  endfunction
  task automatic body();
    rec_t t;
    el_t v;
    t.e[1].q.push_back(4); v = t.e[1];
    $display("%0d %0d", v.q[0], count(t.e[1]));
  endtask
  initial body();
endmodule
