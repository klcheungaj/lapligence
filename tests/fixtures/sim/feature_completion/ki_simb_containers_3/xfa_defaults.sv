`timescale 1ns/1ns
module tb;
  int va[int][2][int];
  int vq[$][2][int];
  int t[2][int];
  string vs[$][2][string];
  string ts[2][string];
  initial begin
    va[3][0] = '{1: 10, default: 7};
    va[3][1] = '{default: -1};
    va[4] = va[3];
    $display("a %0d %0d %0d %0d %0d", va[4][0][1], va[4][0][99], va[4][1][5], va[4][0].num(), va[4][1].num());
    vq.push_back(va[4]);
    $display("b %0d %0d %0d", vq[0][0][8], vq[0][1][8], vq[0][0][1]);
    vq[0][0] = '{2: 20};
    va[5] = vq[0];
    $display("c %0d %0d %0d", va[5][0][2], va[5][0][3], va[5][1][3]);
    t = va[4];
    $display("d %0d %0d %0d", t[0][42], t[1][42], t[0].num());
    vq.push_back(t);
    $display("e %0d %0d", vq[1][0][8], vq[1][1][8]);
    t[0] = '{2: 20};
    va[6] = t;
    $display("f %0d %0d %0d", va[6][0][2], va[6][0][3], va[6][1][3]);
    vs.push_back('{'{"x": "ex", default: "dflt"}, '{default: "q"}});
    vs.push_back(vs[0]);
    vs[1][0]["y"] = "why";
    $display("g %s %s %s %0d %0d %s", vs[1][0]["x"], vs[1][0]["zz"], vs[1][0]["y"], vs[0][0].num(), vs[1][0].num(), vs[1][1]["r"]);
    ts = vs.pop_front();
    $display("h %s %s %s %0d", ts[0]["q"], ts[0]["x"], ts[1]["w"], vs.size());
    vs[0] = ts;
    $display("i %s %s %0d", vs[0][0]["n"], vs[0][1]["n"], vs[0][0].num());
    $finish;
  end
endmodule
