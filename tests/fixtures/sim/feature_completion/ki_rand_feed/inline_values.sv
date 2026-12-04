// randfeed: inline constraints (18.7) reading caller storage that is not a
// plain packed variable (a record with a string member, a large fixed array,
// class handles, a string formal), the caller's ref formal after
// pre_randomize() changed the variable it refers to (18.6.2), and an inline
// constraint reached again through post_randomize() (a recursive call).
class node_c;
  rand bit [7:0] v;
  int depth;
  node_c child;
  function new(int depth);
    this.depth = depth;
  endfunction
  function void build(int limit);
    int lo = depth * 10;
    if (depth >= limit) return;
    child = new(depth + 1);
    void'(child.randomize() with { v == lo + limit; });
  endfunction
  function void post_randomize();
    build(3);
  endfunction
endclass

class pick_c;
  rand bit [7:0] a, b, c, d, e;
endclass

class holder_c;
  int field = 77;
endclass

class bump_c;
  static int level = 5;
  rand bit [7:0] v;
  function void pre_randomize();
    level = level + 10;
  endfunction
endclass

typedef struct { int a; string s; } rec_t;

module tb;
  function automatic void kinds(input string sin, holder_c hin);
    pick_c p = new;
    rec_t rec;
    holder_c h = new;
    int big[40];
    rec.a = 5;
    rec.s = "abcdefg";
    big[39] = 66;
    if (!p.randomize() with {
      a == rec.a + big[0] + 2;
      b == rec.s.len() + rec.a;
      c == h.field;
      d == big[39] + sin.len();
      e == hin.field + 1;
    }) $display("kinds failed");
    $display("a=%0d b=%0d c=%0d d=%0d e=%0d", p.a, p.b, p.c, p.d, p.e);
  endfunction

  // The constraint reads the variable `r` refers to when the solver reads
  // its state, after pre_randomize() has run.
  function automatic void after_pre(ref int r);
    bump_c b = new;
    if (!b.randomize() with { v == r; }) $display("after_pre failed");
    $display("after pre_randomize: v=%0d level=%0d", b.v, bump_c::level);
  endfunction

  initial begin
    automatic node_c root = new(0);
    automatic node_c n;
    automatic holder_c h = new;
    h.field = 3;
    kinds("xyz", h);
    after_pre(bump_c::level);
    void'(root.randomize() with { v == 1; });
    n = root;
    while (n != null) begin
      $display("depth=%0d v=%0d", n.depth, n.v);
      n = n.child;
    end
    $finish;
  end
endmodule
