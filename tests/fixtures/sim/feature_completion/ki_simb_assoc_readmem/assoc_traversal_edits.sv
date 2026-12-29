`timescale 1ns / 1ps
// Inserts and deletes between the steps of first/next/last/prev traversals
// of associative arrays with int, longint, wide and string keys, small and
// large (thousands of entries); next and prev from deleted and absent keys.
module tb;
  int aa[int];
  string sa[string];
  int big[int];
  int wide[bit [99:0]];
  longint addr[longint];
  int k, n, visits, sum, status;
  longint lk, lsum;
  bit [99:0] wk;
  string s;

  initial begin
    // Small int array: delete the current key and the next one, insert
    // ahead of and behind the traversal.
    for (int i = 0; i < 20; i++) aa[i * 10] = i;
    n = 0;
    status = aa.first(k);
    while (status) begin
      n++;
      $write(" %0d", k);
      if (k % 30 == 0) aa.delete(k);
      if (k % 40 == 0) aa.delete(k + 10);
      if (k == 50) aa[55] = 99;
      if (k == 70) aa[5] = 98;
      status = aa.next(k);
    end
    $display("");
    $display("aa visited %0d num %0d", n, aa.num());
    foreach (aa[i]) $write(" %0d:%0d", i, aa[i]);
    $display("");

    // next and prev from a deleted key and from keys past both ends.
    k = 100;
    aa.delete(100);
    status = aa.prev(k);
    $display("prev of deleted 100: %0d -> %0d", status, k);
    k = 100;
    status = aa.next(k);
    $display("next of deleted 100: %0d -> %0d", status, k);
    k = 1000;
    status = aa.next(k);
    $display("next past the end: %0d -> %0d", status, k);
    k = -5;
    status = aa.prev(k);
    $display("prev before the start: %0d -> %0d", status, k);
    k = -5;
    status = aa.next(k);
    $display("next before the start: %0d -> %0d", status, k);

    // Backward traversal deleting every visited key and inserting below.
    n = 0;
    status = aa.last(k);
    while (status) begin
      n++;
      aa.delete(k);
      if (k == 150) aa[149] = 7;
      status = aa.prev(k);
    end
    $display("backward visited %0d num %0d", n, aa.num());
    status = aa.first(k);
    $display("first of empty: %0d", status);

    // Large array: keys inserted in a scattered order, then thinned and
    // refilled while traversing in both directions.
    for (int i = 0; i < 20000; i++) big[(i * 7919) % 20011 - 10000] = i;
    $display("big num %0d", big.num());
    status = big.first(k);
    $display("big first %0d", k);
    status = big.last(k);
    $display("big last %0d", k);
    visits = 0;
    sum = 0;
    status = big.first(k);
    while (status) begin
      visits++;
      sum += k;
      if (k % 3 == 0) big.delete(k);
      if (k % 1000 == 7) big[k + 1] = -1;
      status = big.next(k);
    end
    $display("big forward visits %0d sum %0d num %0d", visits, sum, big.num());
    visits = 0;
    sum = 0;
    status = big.last(k);
    while (status) begin
      visits++;
      sum += k;
      if (k % 5 == 0) big.delete(k);
      if (k % 997 == 0) big[k - 2] = -2;
      status = big.prev(k);
    end
    $display("big backward visits %0d sum %0d num %0d", visits, sum, big.num());
    for (int i = -10000; i < 10011; i += 1234) begin
      k = i;
      big.delete(k);
      status = big.prev(k);
      $write(" p%0d:%0d", i, k);
      k = i;
      status = big.next(k);
      $write(" n%0d:%0d", i, k);
    end
    $display("");
    status = big.first(k);
    while (status) begin
      big.delete(k);
      status = big.next(k);
    end
    $display("big drained num %0d", big.num());

    // String keys.
    sa["delta"] = "d";
    sa["alpha"] = "a";
    sa["echo"] = "e";
    sa["charlie"] = "c";
    sa["bravo"] = "b";
    sa[""] = "empty";
    status = sa.first(s);
    while (status) begin
      $write(" [%s]", s);
      if (s == "bravo") sa.delete("charlie");
      if (s == "charlie2") sa.delete(s);
      if (s == "alpha") sa["charlie2"] = "c2";
      status = sa.next(s);
    end
    $display("");
    s = "charlie";
    status = sa.prev(s);
    $display("string prev of deleted: %0d -> [%s]", status, s);
    s = "charlie";
    status = sa.next(s);
    $display("string next of deleted: %0d -> [%s]", status, s);
    s = "zulu";
    status = sa.next(s);
    $display("string next past the end: %0d -> [%s]", status, s);

    // Wide keys.
    for (int i = 0; i < 300; i++) begin
      wk = 100'(i) << 70;
      wk = wk | 100'(i * 3);
      wide[wk] = i;
    end
    visits = 0;
    status = wide.first(wk);
    while (status) begin
      visits++;
      if (wide[wk] % 4 == 0) wide.delete(wk);
      status = wide.next(wk);
    end
    $display("wide visits %0d num %0d", visits, wide.num());
    wk = 100'(150) << 70;
    status = wide.prev(wk);
    $display("wide prev %0d -> %h", status, wk);

    // Signed 64-bit keys spread over the whole range.
    lk = 64'h0123456789abcdef;
    for (int i = 0; i < 3000; i++) begin
      lk = lk * 64'd6364136223846793005 + 64'd1442695040888963407;
      addr[lk] = i;
    end
    lsum = 0;
    visits = 0;
    status = addr.first(lk);
    while (status) begin
      visits++;
      lsum = lsum ^ (lk + visits);
      if (visits % 2 == 0) addr.delete(lk);
      status = addr.next(lk);
    end
    $display("addr visits %0d num %0d checksum %h", visits, addr.num(), lsum);
    status = addr.first(lk);
    $display("addr first %0d", lk);
    status = addr.last(lk);
    $display("addr last %0d", lk);
    $finish;
  end
endmodule
