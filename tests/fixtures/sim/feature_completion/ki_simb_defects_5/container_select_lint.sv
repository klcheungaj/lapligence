// Selects through every mix of fixed, dynamic, associative and queue
// dimensions with constant indices that exceed the packed element range
// (key 9 of an associative array, element 9 of a queue): each index reaches
// the dimension at its position (IEEE 1800-2009 7.4.5, 7.4.6).
`timescale 1ns / 1ns
module tb;
  logic [7:0] laq[int][$];
  logic [7:0] fq[2][$];
  logic [7:0] qf[$][3];
  logic [7:0] da[];
  logic [7:0] dfa[][2];
  logic [7:0] sa[string];
  logic [7:0] q[$];
  logic [7:0] q3[$];
  logic [3:0] m[0:15];
  logic [3:0] m4[0:3];
  logic [7:0] row[3];
  logic [7:0] b;
  logic [3:0] n;
  initial begin
    for (int unsigned i = 0; i < 12; i++) begin
      laq[9].push_back(8'(i + 16));
      fq[1].push_back(8'(i + 32));
      q.push_back(8'(i + 48));
    end
    for (int unsigned i = 0; i < 16; i++) m[i] = 4'(i);
    for (int unsigned i = 0; i < 10; i++) begin
      row = '{8'(i), 8'(i + 1), 8'(i + 2)};
      qf.push_back(row);
    end
    da = new[12];
    dfa = new[12];
    for (int unsigned i = 0; i < 12; i++) begin
      da[i] = 8'(i + 80);
      dfa[i][1] = 8'(i + 96);
    end
    sa["key"] = 8'ha5;

    b = laq[9][0];
    $display("laq[9][0]=%h laq[9][11]=%h bit7=%b", b, laq[9][11], laq[9][0][7]);
    b = fq[1][9];
    $display("fq[1][9]=%h bit3=%b", b, fq[1][9][3]);
    b = qf[9][2];
    $display("qf[9][2]=%h bit1=%b", b, b[1]);
    b = da[9];
    $display("da[9]=%h", b);
    b = dfa[9][1];
    $display("dfa[9][1]=%h", b);
    b = sa["key"];
    $display("sa[key]=%h", b);
    q3 = q[8:10];
    $display("q[8:10]=%h %h %h size=%0d", q3[0], q3[1], q3[2], q3.size());
    m4 = m[9:12];
    $display("m[9:12]=%h %h %h %h", m4[0], m4[1], m4[2], m4[3]);
    n = laq[9][10][7:4];
    $display("laq[9][10][7:4]=%h", n);
    $finish;
  end
endmodule
