use super::super::super::{CodegenOptions, WaveformOptions};
use super::*;
use crate::core::db::Db;

/// The dotted names of the variables of `source` (top `tb`) that keep a
/// shadow after lowering with `options`, sorted, and the number of storages
/// with a shadow (a static local has no dotted name).
fn shadows_with(source: &str, options: &CodegenOptions) -> (Vec<String>, usize) {
    let compiled = crate::core::compile::compile_sources_checked(
        &[crate::core::compile::OwnedSource::compilation_unit(
            "nba_shadows.sv",
            source,
        )],
        &crate::core::compile::CompileOpts {
            top: Some("tb".to_owned()),
            ..Default::default()
        },
    )
    .unwrap();
    let database = Db::from_slang(&compiled.snapshot).unwrap();
    let mut lowered = super::super::super::lower_model(&database, options).unwrap();
    // As generation does before it assigns the shadows.
    if !super::super::super::keeps_vpi_catalog(options, &lowered.model) {
        lowered.model.vpi_catalog = false;
    }
    let count = assign_nba_shadows(&mut lowered.model, &lowered.monitor_reads);
    let model = &lowered.model;
    let mut names = model
        .signals
        .iter()
        .enumerate()
        .filter(|(index, _)| model.nba_shadowed(*index))
        .filter_map(|(_, signal)| signal.hdl_name.as_deref())
        .map(|name| name.replace('\u{1f}', "."))
        .collect::<Vec<_>>();
    names.sort();
    names.dedup();
    let storages = model
        .signals
        .iter()
        .enumerate()
        .filter(|(index, signal)| model.nba_shadowed(*index) && signal.alias.is_none())
        .map(|(_, signal)| signal.c_name.as_str())
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(count, storages.len(), "{names:?}");
    (names, count)
}

/// The dotted names of the variables with a shadow (see [`shadows_with`]).
fn shadowed_with(source: &str, options: &CodegenOptions) -> Vec<String> {
    shadows_with(source, options).0
}

fn shadowed(source: &str) -> Vec<String> {
    shadowed_with(source, &CodegenOptions::default())
}

fn names(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| item.to_string()).collect()
}

#[test]
fn clocked_nonblocking_targets_of_one_procedure_qualify() {
    let source = "module tb; logic clk; logic [7:0] d, q, r, s, t; logic [2:0] i;
           typedef struct packed { logic [3:0] hi, lo; } pair_t;
           pair_t p;
           always_ff @(posedge clk) begin
             q <= d; q <= d + 8'd1;
             r[3:0] <= d[3:0];
             s[i] <= d[0];
             t[i +: 2] <= d[1:0];
             p.lo <= d[3:0];
           end
           initial begin clk = 0; d = 1; i = 2; end
         endmodule";
    assert_eq!(
        shadowed(source),
        names(&["tb.p", "tb.q", "tb.r", "tb.s", "tb.t"])
    );
}

#[test]
fn each_procedure_keeps_its_own_targets() {
    let source = "module tb; logic clk; logic [3:0] a, b;
           always @(posedge clk) a <= b + 4'd1;
           always @(posedge clk) b <= a;
         endmodule";
    assert_eq!(shadowed(source), names(&["tb.a", "tb.b"]));
}

#[test]
fn a_declaration_initializer_before_the_processes_is_allowed() {
    let source = "module tb; logic clk; logic [3:0] q = 4'd5;
           always_ff @(posedge clk) q <= q + 4'd1;
         endmodule";
    assert_eq!(shadowed(source), names(&["tb.q"]));
}

#[test]
fn another_writer_keeps_the_records() {
    // Each variable but `comb` and `ctl` has one shadow site and one other
    // write; `comb` is written by an `always_comb` procedure only, `ctl` by
    // its shadow site only.
    let source = "module tb; logic clk; logic [3:0] d, ctl;
           logic [3:0] blocking, second, forked, called, delayed, evented, forced, task_out;
           logic [3:0] concat_hi, concat_lo, comb, init;
           task automatic put(output logic [3:0] o); o = 4'd1; endtask
           task automatic nba_in_task(); called <= 4'd2; endtask
           always @(posedge clk) begin
             blocking <= d; second <= d; forked <= d; called <= d; delayed <= d;
             evented <= d; forced <= d; task_out <= d; concat_hi <= d; init <= d;
             ctl <= d;
           end
           initial blocking = 4'd0;
           always @(posedge clk) second <= 4'd1;
           always @(posedge clk) fork forked <= 4'd1; join_none
           always @(posedge clk) nba_in_task();
           always @(posedge clk) delayed <= #1 4'd1;
           always @(posedge clk) evented <= @(negedge clk) 4'd1;
           initial begin #5 force forced = 4'd1; #5 release forced; end
           always @(negedge clk) put(task_out);
           always @(posedge clk) {concat_hi, concat_lo} <= {d, d};
           always_comb comb <= d;
           initial init <= 4'd0;
         endmodule";
    assert_eq!(shadowed(source), names(&["tb.ctl"]));
}

#[test]
fn an_address_or_reference_actual_keeps_the_records() {
    let source = "module tb; logic clk; logic [3:0] d, by_ref, plusarg, ctl;
           task automatic bump(ref logic [3:0] v); v = v + 4'd1; endtask
           always @(posedge clk) begin by_ref <= d; plusarg <= d; ctl <= d; end
           initial begin #3 bump(by_ref); end
           initial if ($value$plusargs(\"v=%d\", plusarg)) $display(\"%0d\", plusarg);
         endmodule";
    assert_eq!(shadowed(source), names(&["tb.ctl"]));
}

#[test]
fn program_checker_and_clocking_drives_keep_the_records() {
    let source = "module tb; logic clk; logic [3:0] d, driven, ctl;
           clocking cb @(posedge clk); output driven; endclocking
           always @(posedge clk) begin driven <= d; ctl <= d; end
           initial begin @(cb); cb.driven <= 4'd1; end
         endmodule";
    assert_eq!(shadowed(source), names(&["tb.ctl"]));
    let source = "program p(input logic clk, output logic [3:0] q);
           initial forever @(posedge clk) q <= q + 4'd1;
         endprogram
         module tb; logic clk; logic [3:0] q; p u(clk, q); endmodule";
    assert_eq!(shadowed(source), Vec::<String>::new());
}

/// A variable port that shares its actual's storage (decision A21-D1) and
/// a `wire` actual collapsed onto its variable formal (A21-D2) have the
/// shadow of that storage under both names.
#[test]
fn ports_follow_their_storage() {
    let source = "module child(input logic clk, input logic [3:0] d,
                         output logic [3:0] q, output logic [3:0] n);
           always_ff @(posedge clk) begin q <= d; n <= d; end
         endmodule
         module tb; logic clk; logic [3:0] d, w; wire [3:0] wn;
           always_ff @(posedge clk) d <= d + 4'd1;
           child u(.clk(clk), .d(d), .q(w), .n(wn));
         endmodule";
    assert_eq!(
        shadowed(source),
        names(&["tb.d", "tb.u.d", "tb.u.n", "tb.u.q", "tb.w", "tb.wn"])
    );
}

#[test]
fn per_storage_consumers_of_each_write_keep_the_records() {
    // A monitored target and a clocking input (sampled with history) keep
    // their records; a `$strobe` reads in Postponed and an assertion reads
    // values sampled at the start of the step, so their targets qualify.
    let source = "module tb; logic clk; logic [3:0] d, monitored, sampled, strobed, asserted;
           clocking cb @(posedge clk); input #1 sampled; endclocking
           always @(posedge clk) begin
             monitored <= d; sampled <= d; strobed <= d; asserted <= d;
           end
           initial $monitor(\"%0d\", monitored);
           initial begin @(cb); $display(\"%0d\", cb.sampled); end
           always @(posedge clk) $strobe(\"%0d\", strobed);
           assert property (@(posedge clk) asserted != 4'hf);
         endmodule";
    assert_eq!(shadowed(source), names(&["tb.asserted", "tb.strobed"]));
}

#[test]
fn model_wide_consumers_of_each_write_keep_every_record() {
    let source = "module tb; logic clk; logic [3:0] d, q;
           initial $dumpvars;
           always_ff @(posedge clk) q <= d;
         endmodule";
    // The default dump writes end-of-step values (S47-D14).
    assert_eq!(shadowed(source), names(&["tb.q"]));
    assert_eq!(
        shadowed_with(
            source,
            &CodegenOptions {
                waveform: Some(WaveformOptions {
                    file: "w.vcd".to_owned(),
                    depth: 0,
                }),
                ..Default::default()
            },
        ),
        names(&["tb.q"])
    );
    // The per-delta dump records each write (S47-D15).
    let deltas = CodegenOptions {
        wave_deltas: true,
        ..Default::default()
    };
    assert_eq!(shadowed_with(source, &deltas), Vec::<String>::new());
    // A VPI application may write, delay-write or force any variable.
    let vpi = CodegenOptions {
        vpi: true,
        ..Default::default()
    };
    assert_eq!(shadowed_with(source, &vpi), Vec::<String>::new());
    // An opaque `$monitor` argument may name any storage.
    let source = "module tb; logic clk; logic [3:0] d, q;
           class c; logic [3:0] v; endclass
           c h = new;
           initial $monitor(\"%0d\", h.v);
           always_ff @(posedge clk) q <= d;
         endmodule";
    assert_eq!(shadowed(source), Vec::<String>::new());
}

#[test]
fn a_virtual_interface_member_keeps_the_records() {
    let source = "interface bus(input logic clk); logic [3:0] q; logic [3:0] own;
           always_ff @(posedge clk) begin q <= q + 4'd1; own <= own + 4'd1; end
         endinterface
         module tb; logic clk; logic [3:0] ctl; bus b(clk);
           virtual bus vb;
           always_ff @(posedge clk) ctl <= ctl + 4'd1;
           initial begin vb = b; #1 $display(\"%0d\", vb.own); end
         endmodule";
    assert_eq!(shadowed(source), names(&["tb.ctl"]));
}

/// A static variable of the procedure is model storage like a module
/// variable: `held` and `q` keep shadows (`held` has no dotted name).
#[test]
fn a_static_local_of_the_procedure_qualifies() {
    let source = "module tb; logic clk; logic [3:0] d, q;
           always_ff @(posedge clk) begin : ff
             static logic [3:0] held;
             held <= d;
             q <= held;
           end
         endmodule";
    let (shadowed, storages) = shadows_with(source, &CodegenOptions::default());
    assert_eq!((shadowed, storages), (names(&["tb.q"]), 2));
}
