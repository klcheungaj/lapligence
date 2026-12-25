// A conditional operator of module fixed arrays of integral records as a
// whole value into a queue of such arrays is not supported: only a whole
// array variable holds the records' images.
module tb;
  typedef struct { int k; int v; } ii_t;
  typedef ii_t ii2_t[2];
  ii2_t fa, fb;
  ii2_t qa[$];
  bit c;
  initial begin
    qa.push_back(c ? fa : fb);
    $display("%0d", qa.size());
  end
endmodule
