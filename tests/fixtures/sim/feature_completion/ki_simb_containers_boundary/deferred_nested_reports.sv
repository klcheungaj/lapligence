// `$strobe` and `$monitor` arguments that name a queue nested in a container
// element, a queue member of a record element or a class property through a
// computed handle: each is evaluated where the report prints, at the end of
// the time slot, and a monitor reports when a printed value changes, also
// when the handle expression selects another object (IEEE 1800-2009
// 21.2.2, 21.2.3; decision S25-D9). The expected output is that of the
// equivalent `$display` form the readme names.
`timescale 1ns/1ns
module tb;
  class C;
    int q[$];
  endclass
  typedef struct { int id; int m[$]; } rec_t;
  C list[$];
  C c;
  int qq[$][$];
  int aq[string][$];
  rec_t rq[$];
  int i;
  initial begin
    c = new;
    list.push_back(c);
    c = new;
    list.push_back(c);
    list[0].q = '{1};
    i = 0;
    qq.push_back({});
    qq[0].push_back(1);
    aq["x"] = '{4, 5};
    rq.push_back('{id: 1, m: '{7}});
    $strobe("s %p %0d %0d", qq[0], list[i].q.size(), list[i].q[$]);
    $monitor("%0t m %p %0d %p %0d", $time, aq["x"], list[i].q.size(), rq[0].m, qq[0][1]);
    qq[0].push_back(2);
    list[0].q.push_back(2);
    #1 aq["x"].push_back(6);
    #1 i = 1;
    #1 list[1].q.push_back(5);
    #1 rq[0].m.push_back(8);
    #1 $strobe("t %p %p", aq["x"], rq[0].m);
    aq["x"].delete();
    rq[0].m = {};
    #1 qq[0][1] = 3;
    #1 $finish;
  end
endmodule
