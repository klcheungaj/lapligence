// Sibling blocks whose automatic variables (65 bits wide, so each keeps a
// frame cell) live across a delay, the second of each pair holding the next
// pair: the frame of `ladder` overlays two definitions per level, 80 in all,
// past what C11 guarantees (63).
`timescale 1ns/1ns
module tb;
  int s = 0;

  task automatic ladder();
    begin logic [64:0] a0; a0 = s + 0; #1; s += a0; end
    begin logic [64:0] b0; b0 = s ^ 0; #1;
    begin logic [64:0] a1; a1 = s + 1; #1; s += a1; end
    begin logic [64:0] b1; b1 = s ^ 1; #1;
    begin logic [64:0] a2; a2 = s + 2; #1; s += a2; end
    begin logic [64:0] b2; b2 = s ^ 2; #1;
    begin logic [64:0] a3; a3 = s + 3; #1; s += a3; end
    begin logic [64:0] b3; b3 = s ^ 3; #1;
    begin logic [64:0] a4; a4 = s + 4; #1; s += a4; end
    begin logic [64:0] b4; b4 = s ^ 4; #1;
    begin logic [64:0] a5; a5 = s + 5; #1; s += a5; end
    begin logic [64:0] b5; b5 = s ^ 5; #1;
    begin logic [64:0] a6; a6 = s + 6; #1; s += a6; end
    begin logic [64:0] b6; b6 = s ^ 6; #1;
    begin logic [64:0] a7; a7 = s + 7; #1; s += a7; end
    begin logic [64:0] b7; b7 = s ^ 7; #1;
    begin logic [64:0] a8; a8 = s + 8; #1; s += a8; end
    begin logic [64:0] b8; b8 = s ^ 8; #1;
    begin logic [64:0] a9; a9 = s + 9; #1; s += a9; end
    begin logic [64:0] b9; b9 = s ^ 9; #1;
    begin logic [64:0] a10; a10 = s + 10; #1; s += a10; end
    begin logic [64:0] b10; b10 = s ^ 10; #1;
    begin logic [64:0] a11; a11 = s + 11; #1; s += a11; end
    begin logic [64:0] b11; b11 = s ^ 11; #1;
    begin logic [64:0] a12; a12 = s + 12; #1; s += a12; end
    begin logic [64:0] b12; b12 = s ^ 12; #1;
    begin logic [64:0] a13; a13 = s + 13; #1; s += a13; end
    begin logic [64:0] b13; b13 = s ^ 13; #1;
    begin logic [64:0] a14; a14 = s + 14; #1; s += a14; end
    begin logic [64:0] b14; b14 = s ^ 14; #1;
    begin logic [64:0] a15; a15 = s + 15; #1; s += a15; end
    begin logic [64:0] b15; b15 = s ^ 15; #1;
    begin logic [64:0] a16; a16 = s + 16; #1; s += a16; end
    begin logic [64:0] b16; b16 = s ^ 16; #1;
    begin logic [64:0] a17; a17 = s + 17; #1; s += a17; end
    begin logic [64:0] b17; b17 = s ^ 17; #1;
    begin logic [64:0] a18; a18 = s + 18; #1; s += a18; end
    begin logic [64:0] b18; b18 = s ^ 18; #1;
    begin logic [64:0] a19; a19 = s + 19; #1; s += a19; end
    begin logic [64:0] b19; b19 = s ^ 19; #1;
    begin logic [64:0] a20; a20 = s + 20; #1; s += a20; end
    begin logic [64:0] b20; b20 = s ^ 20; #1;
    begin logic [64:0] a21; a21 = s + 21; #1; s += a21; end
    begin logic [64:0] b21; b21 = s ^ 21; #1;
    begin logic [64:0] a22; a22 = s + 22; #1; s += a22; end
    begin logic [64:0] b22; b22 = s ^ 22; #1;
    begin logic [64:0] a23; a23 = s + 23; #1; s += a23; end
    begin logic [64:0] b23; b23 = s ^ 23; #1;
    begin logic [64:0] a24; a24 = s + 24; #1; s += a24; end
    begin logic [64:0] b24; b24 = s ^ 24; #1;
    begin logic [64:0] a25; a25 = s + 25; #1; s += a25; end
    begin logic [64:0] b25; b25 = s ^ 25; #1;
    begin logic [64:0] a26; a26 = s + 26; #1; s += a26; end
    begin logic [64:0] b26; b26 = s ^ 26; #1;
    begin logic [64:0] a27; a27 = s + 27; #1; s += a27; end
    begin logic [64:0] b27; b27 = s ^ 27; #1;
    begin logic [64:0] a28; a28 = s + 28; #1; s += a28; end
    begin logic [64:0] b28; b28 = s ^ 28; #1;
    begin logic [64:0] a29; a29 = s + 29; #1; s += a29; end
    begin logic [64:0] b29; b29 = s ^ 29; #1;
    begin logic [64:0] a30; a30 = s + 30; #1; s += a30; end
    begin logic [64:0] b30; b30 = s ^ 30; #1;
    begin logic [64:0] a31; a31 = s + 31; #1; s += a31; end
    begin logic [64:0] b31; b31 = s ^ 31; #1;
    begin logic [64:0] a32; a32 = s + 32; #1; s += a32; end
    begin logic [64:0] b32; b32 = s ^ 32; #1;
    begin logic [64:0] a33; a33 = s + 33; #1; s += a33; end
    begin logic [64:0] b33; b33 = s ^ 33; #1;
    begin logic [64:0] a34; a34 = s + 34; #1; s += a34; end
    begin logic [64:0] b34; b34 = s ^ 34; #1;
    begin logic [64:0] a35; a35 = s + 35; #1; s += a35; end
    begin logic [64:0] b35; b35 = s ^ 35; #1;
    begin logic [64:0] a36; a36 = s + 36; #1; s += a36; end
    begin logic [64:0] b36; b36 = s ^ 36; #1;
    begin logic [64:0] a37; a37 = s + 37; #1; s += a37; end
    begin logic [64:0] b37; b37 = s ^ 37; #1;
    begin logic [64:0] a38; a38 = s + 38; #1; s += a38; end
    begin logic [64:0] b38; b38 = s ^ 38; #1;
    begin logic [64:0] a39; a39 = s + 39; #1; s += a39; end
    begin logic [64:0] b39; b39 = s ^ 39; #1;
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
