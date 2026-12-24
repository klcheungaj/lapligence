// Byte reads and writes of a string element below a run-time index at a
// fixed level inside a container element that holds a queue or dynamic
// array (`v[k0][k1][k2]` of `string v[int][2][$]`; IEEE 1800-2009 6.16,
// 7.4.6, 7.5, 7.10). Generated as level_mix_strings in ki_simb_defects_7.
module tb;
  int k0, k1, k2, b;
  string s33[][2][];
  task automatic m_DFD;
    s33 = new[2];
    s33[0][0] = new[2];
    s33[0][0][0] = "dfd000";
    s33[0][0][1] = "dfd001";
    s33[0][1] = new[2];
    s33[0][1][0] = "dfd010";
    s33[0][1][1] = "dfd011";
    s33[1][0] = new[2];
    s33[1][0][0] = "dfd100";
    s33[1][0][1] = "dfd101";
    s33[1][1] = new[2];
    s33[1][1][0] = "dfd110";
    s33[1][1][1] = "dfd111";
    k0 = 1; k1 = 1; k2 = 1; b = 1;
    $display("DFD r %s %s %c %c %0d", s33[1][1][1], s33[k0][k1][k2], s33[1][1][1][0], s33[k0][k1][k2][b], s33[0][0][0][9]);
    s33[0][0][0][0] = "X";
    s33[k0][k1][k2][b] = s33[0][0][0][1];
    s33[k0][k1][k2][b + 1] = 8'h5a;
    s33[0][0][0][20] = "Y";
    $display("DFD w %s %s", s33[0][0][0], s33[1][1][1]);
  endtask
  string s34[][2][$];
  task automatic m_DFQ;
    s34 = new[2];
    s34[0][0][0] = "dfq000";
    s34[0][0][1] = "dfq001";
    s34[0][1][0] = "dfq010";
    s34[0][1][1] = "dfq011";
    s34[1][0][0] = "dfq100";
    s34[1][0][1] = "dfq101";
    s34[1][1][0] = "dfq110";
    s34[1][1][1] = "dfq111";
    k0 = 1; k1 = 1; k2 = 1; b = 1;
    $display("DFQ r %s %s %c %c %0d", s34[1][1][1], s34[k0][k1][k2], s34[1][1][1][0], s34[k0][k1][k2][b], s34[0][0][0][9]);
    s34[0][0][0][0] = "X";
    s34[k0][k1][k2][b] = s34[0][0][0][1];
    s34[k0][k1][k2][b + 1] = 8'h5a;
    s34[0][0][0][20] = "Y";
    $display("DFQ w %s %s", s34[0][0][0], s34[1][1][1]);
  endtask
  string s49[$][2][];
  task automatic m_QFD;
    s49[0][0] = new[2];
    s49[0][0][0] = "qfd000";
    s49[0][0][1] = "qfd001";
    s49[0][1] = new[2];
    s49[0][1][0] = "qfd010";
    s49[0][1][1] = "qfd011";
    s49[1][0] = new[2];
    s49[1][0][0] = "qfd100";
    s49[1][0][1] = "qfd101";
    s49[1][1] = new[2];
    s49[1][1][0] = "qfd110";
    s49[1][1][1] = "qfd111";
    k0 = 1; k1 = 1; k2 = 1; b = 1;
    $display("QFD r %s %s %c %c %0d", s49[1][1][1], s49[k0][k1][k2], s49[1][1][1][0], s49[k0][k1][k2][b], s49[0][0][0][9]);
    s49[0][0][0][0] = "X";
    s49[k0][k1][k2][b] = s49[0][0][0][1];
    s49[k0][k1][k2][b + 1] = 8'h5a;
    s49[0][0][0][20] = "Y";
    $display("QFD w %s %s", s49[0][0][0], s49[1][1][1]);
  endtask
  string s50[$][2][$];
  task automatic m_QFQ;
    s50[0][0][0] = "qfq000";
    s50[0][0][1] = "qfq001";
    s50[0][1][0] = "qfq010";
    s50[0][1][1] = "qfq011";
    s50[1][0][0] = "qfq100";
    s50[1][0][1] = "qfq101";
    s50[1][1][0] = "qfq110";
    s50[1][1][1] = "qfq111";
    k0 = 1; k1 = 1; k2 = 1; b = 1;
    $display("QFQ r %s %s %c %c %0d", s50[1][1][1], s50[k0][k1][k2], s50[1][1][1][0], s50[k0][k1][k2][b], s50[0][0][0][9]);
    s50[0][0][0][0] = "X";
    s50[k0][k1][k2][b] = s50[0][0][0][1];
    s50[k0][k1][k2][b + 1] = 8'h5a;
    s50[0][0][0][20] = "Y";
    $display("QFQ w %s %s", s50[0][0][0], s50[1][1][1]);
  endtask
  string s65[int][2][];
  task automatic m_AFD;
    s65[3][0] = new[2];
    s65[3][0][0] = "afd300";
    s65[3][0][1] = "afd301";
    s65[3][1] = new[2];
    s65[3][1][0] = "afd310";
    s65[3][1][1] = "afd311";
    s65[7][0] = new[2];
    s65[7][0][0] = "afd700";
    s65[7][0][1] = "afd701";
    s65[7][1] = new[2];
    s65[7][1][0] = "afd710";
    s65[7][1][1] = "afd711";
    k0 = 7; k1 = 1; k2 = 1; b = 1;
    $display("AFD r %s %s %c %c %0d", s65[7][1][1], s65[k0][k1][k2], s65[7][1][1][0], s65[k0][k1][k2][b], s65[3][0][0][9]);
    s65[3][0][0][0] = "X";
    s65[k0][k1][k2][b] = s65[3][0][0][1];
    s65[k0][k1][k2][b + 1] = 8'h5a;
    s65[3][0][0][20] = "Y";
    $display("AFD w %s %s", s65[3][0][0], s65[7][1][1]);
  endtask
  string s66[int][2][$];
  task automatic m_AFQ;
    s66[3][0][0] = "afq300";
    s66[3][0][1] = "afq301";
    s66[3][1][0] = "afq310";
    s66[3][1][1] = "afq311";
    s66[7][0][0] = "afq700";
    s66[7][0][1] = "afq701";
    s66[7][1][0] = "afq710";
    s66[7][1][1] = "afq711";
    k0 = 7; k1 = 1; k2 = 1; b = 1;
    $display("AFQ r %s %s %c %c %0d", s66[7][1][1], s66[k0][k1][k2], s66[7][1][1][0], s66[k0][k1][k2][b], s66[3][0][0][9]);
    s66[3][0][0][0] = "X";
    s66[k0][k1][k2][b] = s66[3][0][0][1];
    s66[k0][k1][k2][b + 1] = 8'h5a;
    s66[3][0][0][20] = "Y";
    $display("AFQ w %s %s", s66[3][0][0], s66[7][1][1]);
  endtask
  initial begin
    m_DFD();
    m_DFQ();
    m_QFD();
    m_QFQ();
    m_AFD();
    m_AFQ();
    $finish;
  end
endmodule
