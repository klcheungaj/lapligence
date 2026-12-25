// Decision S38-D11 (always-running assertions and aborts): an assert property
// statement runs its pass statement on every success, vacuous ones included,
// unless assertion action control turns that off. An implication whose
// antecedent has no match and an if without else whose condition is false
// succeed vacuously at every tick; an accept_on whose condition holds during
// an attempt succeeds vacuously, at the start tick or in the time step the
// condition rises; a disabled attempt runs no action.
// $assertvacuousoff stops those pass statements, also after
// $assertnonvacuouson, until $assertpasson; nonvacuous passes still run.
//
// IEEE 1800-2009 16.15.1 (SystemVerilog-1800-2009.txt L26430-26433): "When
// the property for the assert statement is evaluated to be true, the pass
// statements of the action block are executed. ... When the property for the
// assert statement is evaluated to be disabled, no action_block statement is
// executed."
// 20.12 (L35137-35140): "$assertvacuousoff shall stop execution of the pass
// action of all the specified assertions on vacuous success until a
// subsequent $assertpasson. ... By default, the pass action is executed on
// vacuous success."
// 16.15.8 ab) (L27439-27441): "An evaluation attempt of a property of the
// form accept_on(expression_or_dist) property_expr is nonvacuous if, and only
// if, the underlying evaluation attempt of property_expr is nonvacuous and
// expression_or_dist does not hold in any time step of that evaluation
// attempt."
//
// The clock ticks at 5, 15, 25, ...; each phase counts the pass statements
// of two ticks and prints the counts between ticks.
`timescale 1ns / 1ns
module tb;
  logic clk = 1'b0, a = 1'b0, b = 1'b1, c = 1'b1, d = 1'b1;
  int n_imp, n_if, n_nv, n_acc, n_dis, n_fail;
  always #5 clk = ~clk;
  p_imp: assert property (@(posedge clk) a |-> b) n_imp++; else n_fail++;
  p_if: assert property (@(posedge clk) if (a) b) n_if++; else n_fail++;
  p_nv: assert property (@(posedge clk) b) n_nv++; else n_fail++;
  p_acc: assert property (@(posedge clk) accept_on (c) (1'b1 ##1 b)) n_acc++; else n_fail++;
  p_dis: assert property (@(posedge clk) disable iff (d) b) n_dis++; else n_fail++;
  task automatic report(int phase);
    $display("phase %0d: imp %0d if %0d nv %0d acc %0d dis %0d fail %0d", phase, n_imp, n_if,
             n_nv, n_acc, n_dis, n_fail);
    n_imp = 0; n_if = 0; n_nv = 0; n_acc = 0; n_dis = 0;
  endtask
  initial begin
    #12 c = 1'b0; d = 1'b0;   // 12
    #6 report(1);             // 18
    #1 $assertvacuousoff;     // 19
    #8 c = 1'b1;              // 27: aborts the attempt begun at 25
    #5 c = 1'b0;              // 32
    #6 report(2);             // 38
    #1 $assertnonvacuouson;   // 39
    #8 c = 1'b1;              // 47: aborts the attempt begun at 45
    #5 c = 1'b0;              // 52
    #6 report(3);             // 58
    #1 $assertpasson;         // 59
    #8 c = 1'b1;              // 67: aborts the attempt begun at 65
    #11 report(4);            // 78
    $finish;
  end
endmodule
