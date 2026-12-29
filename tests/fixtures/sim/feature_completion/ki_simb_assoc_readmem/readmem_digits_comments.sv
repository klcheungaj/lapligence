`timescale 1ns / 1ps
// $readmemh/$readmemb of words with `_` separators, X and Z digits, line and
// block comments and `@` addresses into a selected address range, into
// four-state, two-state and 100-bit memories; and a file of more than 64 KiB
// with comments and addresses between words. The model writes every file.
module tb;
  logic [15:0] mem[0:11];
  bit [15:0] twostate[0:11];
  logic [7:0] mb[0:5];
  logic [99:0] w[0:7];
  logic [31:0] big[0:19999];
  int fd, sum, unknown;

  initial begin
    fd = $fopen("digits.mem", "w");
    $fwrite(fd, "// words for readmem_digits_comments.sv\n@4\n1_2_3_4  /* a block\n");
    $fwrite(fd, "comment */ abcd\nxX_zZ   // x and z digits\n1x2z\n@2 00_01\n");
    $fwrite(fd, "/* ending */ ffff\n");
    $fclose(fd);
    fd = $fopen("digits_b.mem", "w");
    $fwrite(fd, "// binary words\n1010_1x0z\n@3\nzzzz_0000 // high Z\n0_0_0_1\nx\n");
    $fclose(fd);
    fd = $fopen("wide.mem", "w");
    $fwrite(fd, "@1\n123456789abcdef0123456789\nx1\nz_0\nf\n");
    $fwrite(fd, "/* wide row 5 */ @5 0000000000000000000000001\n");
    $fclose(fd);

    $readmemh("digits.mem", mem, 2, 9);
    foreach (mem[i]) $display("mem[%0d] = %h", i, mem[i]);
    $readmemh("digits.mem", twostate, 2, 9);
    foreach (twostate[i]) $display("twostate[%0d] = %h", i, twostate[i]);
    $readmemb("digits_b.mem", mb);
    foreach (mb[i]) $display("mb[%0d] = %b", i, mb[i]);
    $readmemh("wide.mem", w);
    foreach (w[i]) $display("w[%0d] = %h", i, w[i]);

    fd = $fopen("big.mem", "w");
    $fdisplay(fd, "// generated words");
    for (int i = 0; i < 20000; i++) begin
      if (i % 97 == 0) $fdisplay(fd, "/* block %0d", i);
      if (i % 97 == 0) $fdisplay(fd, "   continues */ @%h", i);
      if (i % 13 == 0) $fwrite(fd, "%h_%h // word %0d\n", i[15:8], 16'(i * 3 + 1), i);
      else if (i % 211 == 0) $fwrite(fd, "%h_x\n", i[27:0]);
      else $fwrite(fd, "%h ", i * 7 + 5);
    end
    $fclose(fd);
    $readmemh("big.mem", big);
    sum = 0;
    unknown = 0;
    for (int i = 0; i < 20000; i++) begin
      if ($isunknown(big[i])) unknown++;
      else sum += big[i] ^ i;
    end
    $display("big sum %0d unknown %0d", sum, unknown);
    $display("big[0] %h big[13] %h big[211] %h big[19999] %h", big[0], big[13], big[211],
             big[19999]);
    $finish;
  end
endmodule
