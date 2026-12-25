`timescale 1ns/1ns
module tb;
  int va[int][2][int];
  int vd[][2][int];
  int vq[$][2][int];
  string vs[string][2][string];
  int k;
  initial begin
    va[3][0][5] = 50; va[3][1][6] = 61; va[3][1][7] = 71;
    va[4] = va[3];
    va[4][1][6] = 0;
    $display("A1 %0d %0d %0d %0d %0d", va.num(), va[4][1].num(), va[4][1][6], va[3][1][6], va[4][0][5]);
    $display("A2 %0d %0d", va[3] == va[4], va[3] != va[4]);
    va[4][1][6] = 61;
    $display("A3 %0d", va[3] == va[4]);
    va.delete(4);
    k = 3;
    va[k][1].delete(6);
    $display("A4 %0d %0d %0d", va.num(), va[3][1].num(), va[3][1].exists(7));
    vd = new[3];
    vd[0][1][2] = 12; vd[0][1][3] = 13;
    vd[2] = vd[0];
    vd[1] = va[3];
    vd[2][1][3] = 33;
    $display("D1 %0d %0d %0d %0d %0d", vd[0][1].num(), vd[1][0].num(), vd[2][1].num(), vd[2][1][3], vd[0][1][3]);
    vd = new[4](vd);
    $display("D2 %0d %0d %0d %0d", vd.size(), vd[2][1].num(), vd[2][1][2], vd[3][0].num());
    vq.push_back(va[3]);
    vq.push_front(vd[0]);
    vq.insert(1, vd[2]);
    $display("Q1 %0d %0d %0d %0d", vq.size(), vq[0][1].num(), vq[1][1][3], vq[2][0].num());
    vq[2][0][1] = 1;
    va[9] = vq.pop_back();
    $display("Q2 %0d %0d %0d %0d", vq.size(), va[9][0].num(), va[9][0][1], va[9][0].exists(5));
    vq[0] = vq[1];
    vq[0][1][3] = 3;
    $display("Q3 %0d %0d", vq[0][1][3], vq[1][1][3]);
    vq = '{va[3], va[9], vd[0]};
    $display("Q4 %0d %0d %0d %0d", vq.size(), vq[0][0].num(), vq[1][0].num(), vq[2][1][2]);
    vq.delete(1);
    $display("Q5 %0d %0d", vq.size(), vq[1][1][3]);
    vs["a"][0]["x"] = "ax"; vs["a"][1]["y"] = "ay";
    vs["b"] = vs["a"];
    vs["b"][1]["y"] = "by";
    $display("S1 %s %s %0d %0d", vs["a"][1]["y"], vs["b"][1]["y"], vs["b"][0].num(), vs.num());
    $display("S2 %p", vs["b"]);
    $finish;
  end
endmodule
