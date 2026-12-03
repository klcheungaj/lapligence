// A constraint loop over an array that has no elements yet constrains
// nothing (IEEE 1800-2009 18.5.8.1), also when it is the first loop the
// solver expands; a reduction of no elements is the operation's identity
// (18.5.8.2, 7.12.3). The solver's expansion of the empty loop once took an
// offset from a null pointer (undefined behavior caught by the sanitizer
// lane). Lines print relations every legal solution satisfies. See readme.md.
class entry;
  rand bit [3:0] v;
  rand bit [7:0] t;
  bit [3:0] lim[$];
  bit [3:0] dyn[];
  constraint bounded { foreach (lim[i]) v <= lim[i]; }
  constraint each { foreach (dyn[i]) dyn[i] != v; }
  constraint total { t == lim.sum() with (int'(item)); }
endclass

module tb;
  entry o = new;
  int fails, bad;
  initial begin
    repeat (20) begin
      if (!o.randomize()) fails++;
      if (o.t != 8'd0) bad++;
    end
    $display("empty: fails=%0d bad=%0d", fails, bad);
    o.lim.push_back(4'd3);
    o.lim.push_back(4'd5);
    o.dyn = new[2];
    o.dyn[0] = 4'd1;
    o.dyn[1] = 4'd2;
    repeat (20) begin
      if (!o.randomize()) fails++;
      if (o.v > 4'd3 || o.v == 4'd1 || o.v == 4'd2 || o.t != 8'd8) bad++;
    end
    $display("filled: fails=%0d bad=%0d", fails, bad);
    $finish;
  end
endmodule
