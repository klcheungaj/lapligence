// llg-test-fixture: tests/fixtures/sim/feature_completion/ki_simb_hybrid/case_suspensions.sv
// Constant case items that suspend in several items and in the default: in a
// task (a delay, an event control, a wait, a process await in the default)
// and in a process loop (a task call, a fork join, a default written between
// the items, continue and break after a suspension). Known and unknown
// selectors.
`timescale 1ns / 1ns
module tb;
    event go;
    logic ready = 1'b0;
    int unsigned steps = 0;
    process worker;

    task automatic work(input int unsigned n);
        #(n);
        steps += n;
    endtask

    task automatic step(input logic [1:0] s, input process p);
        case (s)
            2'd0: begin
                #2;
                $display("task item 0 at %0t", $time);
            end
            2'd1: begin
                @go;
                $display("task item 1 at %0t", $time);
            end
            2'd2: begin
                wait (ready);
                $display("task item 2 at %0t", $time);
            end
            default: begin
                p.await();
                $display("task default at %0t %s", $time, p.status().name());
            end
        endcase
    endtask

    initial begin
        fork
            begin
                worker = process::self();
                #7;
                $display("worker done at %0t", $time);
            end
        join_none
        #0;
        step(2'd0, worker);
        fork
            #1 ->go;
        join_none
        step(2'd1, worker);
        fork
            #2 ready = 1'b1;
        join_none
        step(2'd2, worker);
        step(2'bx1, worker);
        step(2'd3, worker);
    end

    logic [2:0] modes [7] = '{3'd0, 3'd1, 3'd6, 3'd2, 3'd4, 3'bz10, 3'd5};
    initial begin
        #100;
        foreach (modes[i]) begin
            case (modes[i])
                3'd0: #1;
                3'd1: work(2);
                default: begin
                    wait (steps > 0);
                    #4;
                end
                3'd2: begin
                    fork
                        #1;
                        #3;
                    join
                end
                3'd4: begin
                    #1;
                    $display("mode %0d continue at %0t", i, $time);
                    continue;
                end
                3'd5: begin
                    #2;
                    $display("mode %0d break at %0t", i, $time);
                    break;
                end
            endcase
            $display("mode %0d %b at %0t steps %0d", i, modes[i], $time, steps);
        end
        $display("loop done at %0t", $time);
        $finish(0);
    end
endmodule
