// randfeed: inline constraints (18.7) reading every kind of caller variable
// from every kind of caller: a process, a function, a task, a class method,
// fork branches, nested foreach loops and a ref formal bound to a ref formal.
// Real variables are in inline_real.sv.
// Every constraint has a single solution, so the output holds for any draw.
class kinds_c;
  rand bit [7:0] k_pl, k_fv, k_rf, k_q, k_dsz, k_del, k_dfe, k_fel, k_ffe, k_fsz;
  rand bit [7:0] k_asz, k_ael, k_afe, k_st, k_str, k_this, k_idx, k_cap;
  function void show(string tag);
    $display("%s pl=%0d fv=%0d rf=%0d q=%0d dsz=%0d del=%0d dfe=%0d fel=%0d ffe=%0d fsz=%0d asz=%0d ael=%0d afe=%0d st=%0d str=%0d this=%0d",
             tag, k_pl, k_fv, k_rf, k_q, k_dsz, k_del, k_dfe, k_fel, k_ffe, k_fsz, k_asz, k_ael, k_afe, k_st, k_str, k_this);
  endfunction
endclass

typedef struct { int a; int b; } pair_t;

class owner_c;
  int member = 61;
  int mq[$] = '{3, 4};
  // Class method (a task): `this` properties, formals and locals.
  task automatic go(int fv, ref int rf);
    kinds_c c = new;
    int pl = 6;
    int q[$] = '{5, 6, 8};
    int d[] = '{10, 11, 12, 9};
    int fa[4] = '{20, 21, 22, 23};
    int aa[int];
    pair_t s;
    string str = "method";
    aa[2] = 30;
    s.b = 45;
    #1;
    if (!c.randomize() with {
      k_pl == pl; k_fv == fv; k_rf == rf;
      k_q inside {q}; k_q > 6;
      k_dsz == d.size(); k_del == d[3];
      foreach (d[i]) k_dfe != d[i]; k_dfe inside {[9:13]};
      k_fel == fa[0]; foreach (fa[i]) k_ffe != fa[i]; k_ffe inside {[20:24]}; k_fsz == $size(fa);
      k_asz == aa.size(); k_ael == aa[2]; foreach (aa[i]) k_afe != aa[i]; k_afe inside {[30:31]};
      k_st == s.b; k_str == str.len();
      k_this == member + mq.size();
    }) $display("method failed");
    c.show("method");
  endtask
endclass

module tb;
  int static_v = 12;
  owner_c o;

  // Function: by-value and ref formals, locals of every kind.
  function automatic int run_function(int fv, ref int rf);
    kinds_c c = new;
    int pl = 5;
    int q[$] = '{5, 6, 7};
    int d[] = '{10, 11, 12};
    int fa[4] = '{20, 21, 22, 23};
    int aa[int];
    pair_t s;
    string str = "hello";
    int ok;
    aa[1] = 30;
    aa[3] = 31;
    s.a = 1;
    s.b = 44;
    ok = c.randomize() with {
      k_pl == pl; k_fv == fv; k_rf == rf;
      k_q inside {q}; k_q > 6;
      k_dsz == d.size(); k_del == d[1];
      foreach (d[i]) k_dfe != d[i]; k_dfe inside {[10:13]};
      k_fel == fa[2]; foreach (fa[i]) k_ffe != fa[i]; k_ffe inside {[20:24]}; k_fsz == $size(fa);
      k_asz == aa.size(); k_ael == aa[3]; foreach (aa[i]) k_afe != aa[i]; k_afe inside {[30:32]};
      k_st == s.b; k_str == str.len();
      k_this == static_v;
    };
    c.show("function");
    return ok;
  endfunction

  // Task: the same after a timing control.
  task automatic run_task(int fv, ref int rf);
    kinds_c c = new;
    int pl = 7;
    int q[$] = '{7, 2};
    int d[] = '{1};
    int fa[4] = '{1, 2, 3, 4};
    int aa[int];
    pair_t s;
    string str = "tasks";
    aa[5] = 9;
    s.b = 46;
    #2;
    if (!c.randomize() with {
      k_pl == pl; k_fv == fv; k_rf == rf;
      k_q inside {q}; k_q > 6;
      k_dsz == d.size(); k_del == d[0];
      foreach (d[i]) k_dfe != d[i]; k_dfe inside {[1:2]};
      k_fel == fa[3]; foreach (fa[i]) k_ffe != fa[i]; k_ffe inside {[1:5]}; k_fsz == $size(fa);
      k_asz == aa.size(); k_ael == aa[5]; foreach (aa[i]) k_afe != aa[i]; k_afe inside {[9:10]};
      k_st == s.b; k_str == str.len();
      k_this == 0;
    }) $display("task failed");
    c.show("task");
  endtask

  // Nested ref: a ref formal bound to the caller's ref formal.
  function automatic void inner(ref int r2, input int depth);
    kinds_c c = new;
    if (!c.randomize() with { k_rf == r2; k_idx == depth; }) $display("inner failed");
    $display("nested ref rf=%0d idx=%0d", c.k_rf, c.k_idx);
  endfunction
  function automatic void outer(ref int r1);
    inner(r1, 2);
  endfunction

  initial begin
    automatic kinds_c c = new;
    automatic int pl = 8;
    automatic int q[$] = '{9, 1};
    automatic int d[] = '{4, 5};
    automatic int fa[4] = '{6, 7, 8, 9};
    automatic int aa[int];
    automatic pair_t s;
    automatic string str = "proc";
    automatic int r = 33;
    automatic int grid[2][3];
    aa[0] = 14;
    s.b = 47;
    // Process.
    if (!c.randomize() with {
      k_pl == pl; k_fv == static_v; k_rf == r;
      k_q inside {q}; k_q > 6;
      k_dsz == d.size(); k_del == d[1];
      foreach (d[i]) k_dfe != d[i]; k_dfe inside {[4:6]};
      k_fel == fa[1]; foreach (fa[i]) k_ffe != fa[i]; k_ffe inside {[5:9]}; k_fsz == $size(fa);
      k_asz == aa.size(); k_ael == aa[0]; foreach (aa[i]) k_afe != aa[i]; k_afe inside {[14:15]};
      k_st == s.b; k_str == str.len();
      k_this == 0;
    }) $display("process failed");
    c.show("process");
    $display("function ok=%0d", run_function(17, r));
    run_task(19, r);
    o = new;
    o.go(21, r);
    // Nested foreach: both loop indices and a process local.
    foreach (grid[i, j]) begin
      if (!c.randomize() with { k_idx == i * 10 + j; k_pl == pl + i; }) $display("foreach failed");
      $display("foreach i=%0d j=%0d idx=%0d pl=%0d", i, j, c.k_idx, c.k_pl);
    end
    // Fork branches: automatics a joined and a detached branch capture,
    // with the forking process's locals.
    for (int n = 0; n < 2; n++) begin
      fork
        automatic int cap = n + 40;
        begin
          automatic kinds_c fc = new;
          if (!fc.randomize() with { k_cap == cap; k_pl == pl; k_q inside {q}; k_q > 6; k_str == str.len(); })
            $display("fork failed");
          $display("fork join cap=%0d pl=%0d q=%0d str=%0d", fc.k_cap, fc.k_pl, fc.k_q, fc.k_str);
        end
      join
      fork
        automatic int cap2 = n + 50;
        begin
          automatic kinds_c fc = new;
          #(cap2 - 49);
          if (!fc.randomize() with { k_cap == cap2; }) $display("fork none failed");
          $display("fork join_none cap=%0d", fc.k_cap);
        end
      join_none
    end
    #5;
    outer(r);
    $finish;
  end
endmodule
