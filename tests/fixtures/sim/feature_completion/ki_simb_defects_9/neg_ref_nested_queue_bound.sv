// Boundary of `equivalent_container_results`: a `ref` formal whose nested
// queue has no bound, bound to a variable whose nested queue has one. The
// types are equivalent (SV 6.22.2 e), but the formal would alias storage of
// another bound, so llg rejects the actual with a located diagnostic.
`timescale 1ns/1ns
module tb;
  typedef int u_t[$][$];
  int rb[$][$:1];
  task automatic add(ref u_t a);
    a[0].push_back(5);
  endtask
  initial begin
    rb = '{'{1}};
    add(rb);
    $display("%p", rb);
    $finish;
  end
endmodule
