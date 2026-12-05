`timescale 1ns/1ps
// Queues of strings, class handles and unpacked structs used as FIFOs: front
// pops interleaved with pushes at both ends, insert, delete by index, sort,
// reverse, copies, a bounded queue and pops of an emptied queue.
module tb;
  typedef struct {
    int id;
    string name;
    logic [7:0] code;
  } rec_t;

  class Packet;
    int n;
    function new(int value);
      n = value;
    endfunction
  endclass

  string names[$];
  rec_t recs[$];
  Packet packets[$];
  string window[$:3];

  function automatic string cat_all(input string q[$]);
    string s = "";
    foreach (q[i]) s = {s, (i == 0) ? "" : ",", q[i]};
    return s;
  endfunction

  initial begin
    string s;
    rec_t r;
    Packet p;
    string snapshot[$];
    int total;
    total = 0;
    for (int i = 0; i < 24; i++) begin
      names.push_back($sformatf("a%0d", i));
      names.push_back($sformatf("b%0d", i));
      s = names.pop_front();
      if (i % 5 == 0) names.push_front($sformatf("f%0d", i));
      r.id = i;
      r.name = $sformatf("r%0d", i);
      r.code = i[7:0] * 8'd7;
      recs.push_back(r);
      if (i % 3 == 2) begin
        r = recs.pop_front();
        $display("rec %0d %s %0d", r.id, r.name, r.code);
      end
      p = new(i);
      packets.push_back(p);
      if (i % 2 == 1) begin
        p = packets.pop_front();
        total += p.n;
      end
    end
    $display("names %0d [%s ... %s] total %0d", names.size(), names[0], names[names.size() - 1], total);
    names.insert(2, "ins");
    names.delete(5);
    snapshot = names;
    while (names.size() > 6) s = names.pop_front();
    $display("tail %s", cat_all(names));
    $display("snapshot %0d first %s last %s", snapshot.size(), snapshot[0], snapshot[snapshot.size() - 1]);
    names.sort();
    $display("sorted %s", cat_all(names));
    names.reverse();
    $display("reversed %s", cat_all(names));
    names.push_back("z");
    names.push_front("y");
    $display("ends %s", cat_all(names));
    foreach (recs[k]) if (k < 3 || k + 2 >= recs.size()) $display("recs[%0d] %0d %s %0d", k, recs[k].id, recs[k].name, recs[k].code);
    recs.insert(1, r);
    recs.delete(0);
    $display("recs %0d first %0d last %0d", recs.size(), recs[0].id, recs[recs.size() - 1].id);
    foreach (packets[k]) $write("%0d ", packets[k].n);
    $display("");
    for (int i = 0; i < 9; i++) begin
      window.push_back($sformatf("w%0d", i));
      if (i % 2 == 1) s = window.pop_front();
    end
    $display("window %s", cat_all(window));
    while (names.size() > 0) s = names.pop_front();
    s = names.pop_front();
    $display("emptied %0d '%s'", names.size(), s);
    names.push_back("again");
    $display("again %s %0d", names[0], names.size());
  end
endmodule
