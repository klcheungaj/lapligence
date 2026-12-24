// Fixed arrays that are queue, dynamic and associative elements: elements
// created by a write, by new[] and by push_back of another element, element
// reads and writes, whole-element copies and equality, iteration over the
// keys and a resize that keeps the elements. N = 5000 stores the elements
// on use (large_elements), N = 200 keeps them dense (small_elements).
`timescale 1ns / 1ns
module tb;
  localparam int N = 5000;
  string xs [$][N];
  int xi [$][N];
  string as [int][N];
  logic [7:0] dl [][N];
  string ds [][N];
  int di [][N];
  initial begin
    ds = new[1];
    ds[0][3] = "r3";
    ds[0][N-1] = "end";
    xs.push_back(ds[0]);
    xs.push_back(ds[0]);
    xs[1][5] = "b";
    $display("q %0d %s %s %s [%s] %b", xs.size(), xs[0][3], xs[1][5], xs[1][N-1], xs[0][5],
             xs[0] == ds[0]);
    xs[1][5] = "";
    $display("eq %b %b", xs[0] == xs[1], xs[1] != ds[0]);
    di = new[1];
    xi.push_front(di[0]);
    xi[0][N-1] = 9;
    xi[0][0] = -1;
    $display("qi %0d %0d %0d", xi[0][N-1], xi[0][0], xi[0][1]);
    as[2] = xs[0];
    as[2][6] = "six";
    as[7][1] = "one";
    $display("aa %0d %s %s %s [%s]", as.size(), as[2][3], as[2][6], as[7][1], as[7][2]);
    foreach (as[k]) $display("key %0d [%s]", k, as[k][N-1]);
    dl = new[2];
    dl[1][100] = 8'h3c;
    dl[0] = dl[1];
    dl[0][101] = 8'h01;
    $display("dyn %h %h %h %b", dl[0][100], dl[0][101], dl[1][101], dl[0] == dl[1]);
    dl = new[3](dl);
    $display("resize %0d %h %h", dl.size(), dl[1][100], dl[2][100]);
    $finish;
  end
endmodule
