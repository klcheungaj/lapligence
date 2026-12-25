// SIM-007 boundary: each element of a member array of a module record owns its
// own queue, so a statement naming the queue of the element a run-time index
// chooses lowers once per element (`ki_simb_defects_13`). A condition may
// evaluate it again, so there it rejects with its location; a constant index
// (`m.e[1].q`) and a fixed array of records (`a[k].q`) work.
module tb;
    typedef struct { int q[$]; int e2; } el_t;
    typedef struct { el_t e[3]; string n; } mr_t;
    mr_t m;
    int k = 1;
    initial begin
        m.e[k].q.push_back(1);
        if (m.e[k].q.size() == 1) $display("one");
        $finish(0);
    end
endmodule
