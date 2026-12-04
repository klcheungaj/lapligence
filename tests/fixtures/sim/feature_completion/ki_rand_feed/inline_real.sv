// randfeed: inline constraints (18.7) reading the caller's real variables
// through casts: real locals, input and ref formals, a class property, fixed,
// dynamic and queue real arrays, a fork-captured real and a foreach over a
// real array, from a process, a function, a task, a class method and a fork
// branch. Every constraint has a single solution. (A process keeps its real
// array dynamic; ki_simb_defects_4 covers fixed real arrays in processes.)
class pick_c;
  rand bit [7:0] a, b, c, d;
  function void show(string tag);
    $display("%s a=%0d b=%0d c=%0d d=%0d", tag, a, b, c, d);
  endfunction
endclass

class owner_c;
  real member = 2.0;
  task automatic go(real fv, ref real rf);
    pick_c p = new;
    real lr = 3.0;
    real ra[2] = '{4.0, 5.0};
    #1;
    if (!p.randomize() with {
      a == int'(fv); b == int'(rf); c == int'(lr) + int'(member); d == $rtoi(ra[1]);
    }) $display("method failed");
    p.show("method");
  endtask
endclass

module tb;
  real static_r = 1.5;

  function automatic void run_function(real fv, ref real rf);
    pick_c p = new;
    real lr = 20.0;
    real ra[3] = '{21.0, 22.0, 23.0};
    if (!p.randomize() with {
      a == int'(fv); b == int'(rf); c == int'(lr) + int'(static_r); d == $rtoi(ra[2]);
    }) $display("function failed");
    p.show("function");
  endfunction

  task automatic run_task(real fv, ref real rf);
    pick_c p = new;
    real lr = 30.0;
    real dr[];
    dr = new[2];
    dr[0] = 31.0;
    dr[1] = 32.0;
    #1;
    if (!p.randomize() with {
      a == int'(fv); b == int'(rf); c == int'(lr); d == $rtoi(dr[1]) + dr.size();
    }) $display("task failed");
    p.show("task");
  endtask

  initial begin
    automatic pick_c p = new;
    automatic owner_c o = new;
    automatic real lr = 6.0;
    automatic real ra[];
    automatic real q[$];
    automatic real r = 40.0;
    ra = new[3];
    ra[0] = 7.0;
    ra[1] = 8.0;
    ra[2] = 9.0;
    q.push_back(12.0);
    q.push_back(13.0);
    if (!p.randomize() with {
      a == int'(lr); b == $rtoi(ra[2]); c == $rtoi(q[1]) + q.size(); d == int'(static_r);
    }) $display("process failed");
    p.show("process");
    run_function(17.0, r);
    run_task(19.0, r);
    o.go(21.0, r);
    foreach (ra[i]) begin
      if (!p.randomize() with { a == $rtoi(ra[i]) + i; b == i; c == 0; d == 0; })
        $display("foreach failed");
      p.show("foreach");
    end
    fork
      automatic real cap = lr + 0.6;
      begin
        automatic pick_c fp = new;
        #1;
        if (!fp.randomize() with { a == int'(cap); b == int'(lr); c == 1; d == 2; })
          $display("fork failed");
        fp.show("fork");
      end
    join
    $finish;
  end
endmodule
