// Decision S07-D21: an assignment between a fixed-size array and a dynamic
// array or queue pairs their elements from the left bound for every element
// type, records included: with `p_t rev[2:0]`, `d = rev` gives d[0] = rev[2]
// and `rev = d` gives rev[2] = d[0], as for integers, reals and strings. A
// slice, a subroutine's array, a `new[]` initializer and a concatenation
// item pair the same way.
//
// IEEE 1800-2009 7.6 (SystemVerilog-1800-2009.txt L8436-8441): "Assignment
// shall be done by assigning each element of the source array to the
// corresponding element of the target array. Correspondence between elements
// is determined by the left-to-right order of elements in each array. For
// example, if array A is declared as int A[7:0] and array B is declared as
// int B[1:8], the assignment A = B; will assign element B[1] to element A[7],
// and so on. If the target of the assignment is a queue or dynamic array, it
// shall be resized to have the same number of elements as the source
// expression and assignment shall then follow the same left-to-right element
// correspondence as described above."
//
// Some simulators pair a fixed array of records of integral members with a
// dynamic array or queue by declared index instead (d[0] = rev[0]), while
// they pair other element types from the left bound; llg follows the clause.
module tb;
  typedef struct { int a; byte b; } p_t;
  typedef struct { int a; string s; } s_t;
  int ia[2:0];
  int id[];
  real rr[2:0];
  real rq[$];
  p_t rev[2:0];
  p_t pd[];
  p_t pq[$];
  s_t srev[1:0];
  s_t sd[];
  task automatic t_local();
    p_t lr[1:0];
    lr[1].a = 4; lr[0].a = 6;
    pd = lr;
    $display("local %0d %0d", pd[0].a, pd[1].a);
  endtask
  initial begin
    ia[2] = 2; ia[0] = 10;
    id = ia;
    rr[2] = 2.5; rr[0] = 10.5;
    rq = rr;
    $display("int %0d %0d %0d real %0.1f %0.1f", id[0], id[1], id[2], rq[0], rq[2]);
    rev[2].a = 2; rev[1].a = 1; rev[0].a = 10;
    pd = rev;
    pq = rev;
    $display("record to dynamic %0d %0d %0d queue %0d %0d", pd[0].a, pd[1].a, pd[2].a, pq[0].a,
             pq[2].a);
    pd[0].b = 7;
    pd[2].b = 9;
    rev = pd;
    $display("dynamic to record rev[2] %0d %0d rev[0] %0d %0d", rev[2].a, rev[2].b, rev[0].a,
             rev[0].b);
    srev[1].s = "left"; srev[0].s = "right";
    sd = srev;
    $display("string record to dynamic %s %s", sd[0].s, sd[1].s);
    sd[0].a = 5;
    srev = sd;
    $display("dynamic to string record srev[1] %0d %s srev[0] %0d %s", srev[1].a, srev[1].s,
             srev[0].a, srev[0].s);
    pq = rev[1:0];
    $display("slice %0d %0d", pq[0].a, pq[1].a);
    pd = new[2](rev);
    $display("new %0d %0d", pd[0].a, pd[1].a);
    pq = {rev, rev[0]};
    $display("concatenation %0d %0d %0d %0d", pq[0].a, pq[1].a, pq[2].a, pq[3].a);
    t_local();
    $finish;
  end
endmodule
