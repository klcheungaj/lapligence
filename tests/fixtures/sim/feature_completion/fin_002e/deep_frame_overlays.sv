// Sibling blocks whose automatic variables live across a delay, the second
// of each pair holding the next pair: the frame of `ladder` overlays two
// definitions per level, 80 in all, past what C11 guarantees (63).
`timescale 1ns/1ns
module tb;
  int s = 0;

  task automatic ladder();
    begin int a0; a0 = s + 0; #1; s += a0; end
    begin int b0; b0 = s ^ 0; #1;
    begin int a1; a1 = s + 1; #1; s += a1; end
    begin int b1; b1 = s ^ 1; #1;
    begin int a2; a2 = s + 2; #1; s += a2; end
    begin int b2; b2 = s ^ 2; #1;
    begin int a3; a3 = s + 3; #1; s += a3; end
    begin int b3; b3 = s ^ 3; #1;
    begin int a4; a4 = s + 4; #1; s += a4; end
    begin int b4; b4 = s ^ 4; #1;
    begin int a5; a5 = s + 5; #1; s += a5; end
    begin int b5; b5 = s ^ 5; #1;
    begin int a6; a6 = s + 6; #1; s += a6; end
    begin int b6; b6 = s ^ 6; #1;
    begin int a7; a7 = s + 7; #1; s += a7; end
    begin int b7; b7 = s ^ 7; #1;
    begin int a8; a8 = s + 8; #1; s += a8; end
    begin int b8; b8 = s ^ 8; #1;
    begin int a9; a9 = s + 9; #1; s += a9; end
    begin int b9; b9 = s ^ 9; #1;
    begin int a10; a10 = s + 10; #1; s += a10; end
    begin int b10; b10 = s ^ 10; #1;
    begin int a11; a11 = s + 11; #1; s += a11; end
    begin int b11; b11 = s ^ 11; #1;
    begin int a12; a12 = s + 12; #1; s += a12; end
    begin int b12; b12 = s ^ 12; #1;
    begin int a13; a13 = s + 13; #1; s += a13; end
    begin int b13; b13 = s ^ 13; #1;
    begin int a14; a14 = s + 14; #1; s += a14; end
    begin int b14; b14 = s ^ 14; #1;
    begin int a15; a15 = s + 15; #1; s += a15; end
    begin int b15; b15 = s ^ 15; #1;
    begin int a16; a16 = s + 16; #1; s += a16; end
    begin int b16; b16 = s ^ 16; #1;
    begin int a17; a17 = s + 17; #1; s += a17; end
    begin int b17; b17 = s ^ 17; #1;
    begin int a18; a18 = s + 18; #1; s += a18; end
    begin int b18; b18 = s ^ 18; #1;
    begin int a19; a19 = s + 19; #1; s += a19; end
    begin int b19; b19 = s ^ 19; #1;
    begin int a20; a20 = s + 20; #1; s += a20; end
    begin int b20; b20 = s ^ 20; #1;
    begin int a21; a21 = s + 21; #1; s += a21; end
    begin int b21; b21 = s ^ 21; #1;
    begin int a22; a22 = s + 22; #1; s += a22; end
    begin int b22; b22 = s ^ 22; #1;
    begin int a23; a23 = s + 23; #1; s += a23; end
    begin int b23; b23 = s ^ 23; #1;
    begin int a24; a24 = s + 24; #1; s += a24; end
    begin int b24; b24 = s ^ 24; #1;
    begin int a25; a25 = s + 25; #1; s += a25; end
    begin int b25; b25 = s ^ 25; #1;
    begin int a26; a26 = s + 26; #1; s += a26; end
    begin int b26; b26 = s ^ 26; #1;
    begin int a27; a27 = s + 27; #1; s += a27; end
    begin int b27; b27 = s ^ 27; #1;
    begin int a28; a28 = s + 28; #1; s += a28; end
    begin int b28; b28 = s ^ 28; #1;
    begin int a29; a29 = s + 29; #1; s += a29; end
    begin int b29; b29 = s ^ 29; #1;
    begin int a30; a30 = s + 30; #1; s += a30; end
    begin int b30; b30 = s ^ 30; #1;
    begin int a31; a31 = s + 31; #1; s += a31; end
    begin int b31; b31 = s ^ 31; #1;
    begin int a32; a32 = s + 32; #1; s += a32; end
    begin int b32; b32 = s ^ 32; #1;
    begin int a33; a33 = s + 33; #1; s += a33; end
    begin int b33; b33 = s ^ 33; #1;
    begin int a34; a34 = s + 34; #1; s += a34; end
    begin int b34; b34 = s ^ 34; #1;
    begin int a35; a35 = s + 35; #1; s += a35; end
    begin int b35; b35 = s ^ 35; #1;
    begin int a36; a36 = s + 36; #1; s += a36; end
    begin int b36; b36 = s ^ 36; #1;
    begin int a37; a37 = s + 37; #1; s += a37; end
    begin int b37; b37 = s ^ 37; #1;
    begin int a38; a38 = s + 38; #1; s += a38; end
    begin int b38; b38 = s ^ 38; #1;
    begin int a39; a39 = s + 39; #1; s += a39; end
    begin int b39; b39 = s ^ 39; #1;
    s = s * 3 + 1;
    s += b39; end
    s += b38; end
    s += b37; end
    s += b36; end
    s += b35; end
    s += b34; end
    s += b33; end
    s += b32; end
    s += b31; end
    s += b30; end
    s += b29; end
    s += b28; end
    s += b27; end
    s += b26; end
    s += b25; end
    s += b24; end
    s += b23; end
    s += b22; end
    s += b21; end
    s += b20; end
    s += b19; end
    s += b18; end
    s += b17; end
    s += b16; end
    s += b15; end
    s += b14; end
    s += b13; end
    s += b12; end
    s += b11; end
    s += b10; end
    s += b9; end
    s += b8; end
    s += b7; end
    s += b6; end
    s += b5; end
    s += b4; end
    s += b3; end
    s += b2; end
    s += b1; end
    s += b0; end
  endtask

  initial begin
    ladder();
    $display("ladder s=%0d at %0t", s, $time);
    s = 5;
    ladder();
    $display("again s=%0d at %0t", s, $time);
  end
endmodule
