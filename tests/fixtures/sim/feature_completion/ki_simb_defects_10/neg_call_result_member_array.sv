// A queue member of the record a method returns, selected on the call
// result: rejected with a located diagnostic.
typedef struct { int q[$]; int v; } r_t;
class holder_c;
  r_t m;
  function r_t get(); return m; endfunction
endclass
module tb;
  holder_c h;
  initial begin
    h = new;
    h.m.q = '{1, 2, 3};
    $display("a %0d", h.get().q.size());
  end
endmodule
