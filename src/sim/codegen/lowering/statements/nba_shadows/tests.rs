use super::super::super::{CodegenOptions, WaveformOptions};
use super::*;
use crate::core::db::Db;

/// The dotted names of the variables of `source` (top `tb`) that keep a
/// shadow after lowering with `options`, sorted, and the number of storages
/// with a shadow (a static local has no dotted name).
fn shadows_with(source: &str, options: &CodegenOptions) -> (Vec<String>, usize) {
    let (model, count) = assigned(source, options);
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

/// The model of `source` (top `tb`) lowered with `options`, with its
/// shadows assigned, and the count [`assign_nba_shadows`] returned.
fn assigned(source: &str, options: &CodegenOptions) -> (IrModel, usize) {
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
    (lowered.model, count)
}

/// The dotted names of the arrays of `source` whose cells keep shadows
/// after lowering with `options`, sorted.
fn element_shadowed_with(source: &str, options: &CodegenOptions) -> Vec<String> {
    let (model, _) = assigned(source, options);
    let mut names = model
        .arrays
        .iter()
        .enumerate()
        .filter(|(index, _)| model.nba_element_shadows(*index) != &IrElementShadows::None)
        .map(|(_, array)| array.hdl_name.replace('\u{1f}', "."))
        .collect::<Vec<_>>();
    names.sort();
    names
}

/// The dotted names of the arrays of `source` whose cells keep shadows,
/// sorted, each with the cells of a table of written cells (`None`: a table
/// of every cell).
fn cell_shadows(source: &str) -> Vec<(String, Option<Vec<u64>>)> {
    let (model, _) = assigned(source, &CodegenOptions::default());
    let mut arrays = model
        .arrays
        .iter()
        .enumerate()
        .filter_map(|(index, array)| {
            let cells = match model.nba_element_shadows(index) {
                IrElementShadows::None => return None,
                IrElementShadows::All => None,
                IrElementShadows::Cells(cells) => Some(cells.clone()),
            };
            Some((array.hdl_name.replace('\u{1f}', "."), cells))
        })
        .collect::<Vec<_>>();
    arrays.sort();
    arrays
}

fn element_shadowed(source: &str) -> Vec<String> {
    element_shadowed_with(source, &CodegenOptions::default())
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
    let tasks = CodegenOptions {
        wave_tasks: true,
        ..Default::default()
    };
    assert_eq!(shadowed_with(source, &tasks), names(&["tb.q"]));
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
        wave_tasks: true,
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

/// Every write of these arrays is an untimed nonblocking update of an
/// element of one module procedure: by constant or run-time indices, of a
/// two-dimensional array, with a bit or part select of the element, after a
/// declaration initializer applied before the processes start, in an array
/// of exactly the cell threshold, and in an array `$writememh` only reads.
#[test]
fn clocked_element_targets_of_one_procedure_qualify() {
    let source = "module tb; logic clk; logic [7:0] d; int i, j;
           logic [7:0] fixed_index [0:3]; logic [7:0] run_index [0:3];
           logic [7:0] two_dim [0:1][0:2]; logic [7:0] selected [0:3];
           logic [7:0] initialized [0:3] = '{default: 0};
           logic [7:0] at_threshold [0:255]; logic [7:0] dumped [0:3];
           always_ff @(posedge clk) begin
             fixed_index[0] <= d; fixed_index[0] <= d + 8'd1; fixed_index[3] <= d;
             run_index[i] <= d;
             two_dim[1][j] <= d;
             selected[i][3] <= d[0]; selected[j][7:4] <= d[3:0];
             initialized[i] <= initialized[j] + 8'd1;
             at_threshold[i] <= d;
             dumped[i] <= d;
           end
           final $writememh(\"dumped.hex\", dumped);
         endmodule";
    assert_eq!(
        element_shadowed(source),
        names(&[
            "tb.at_threshold",
            "tb.dumped",
            "tb.fixed_index",
            "tb.initialized",
            "tb.run_index",
            "tb.selected",
            "tb.two_dim",
        ])
    );
}

#[test]
fn other_element_writers_keep_the_records() {
    // Each array but `ctl` has its element updates and one other write or
    // a form the table does not hold: `oversized` and the 1 Mi-cell
    // `memory` have more cells than the threshold, so no table doubles
    // them.
    let source = "module tb; logic clk; logic [3:0] d; int i;
           logic [3:0] ctl [0:3]; logic [3:0] blocking [0:3]; logic [3:0] second [0:3];
           logic [3:0] whole [0:3]; logic [3:0] source_array [0:3];
           logic [3:0] delayed [0:3]; logic [3:0] forced [0:3]; logic [3:0] monitored [0:3];
           logic [3:0] loaded [0:3]; logic [3:0] passed [0:3]; logic [3:0] by_ref [0:3];
           logic [3:0] oversized [0:256]; real reals [0:3]; logic [3:0] filled [0:3];
           logic [7:0] memory [0:1048575];
           task automatic put(output logic [3:0] o [0:3]); o = '{default: 0}; endtask
           task automatic bump(ref logic [3:0] v); v = v + 4'd1; endtask
           always @(posedge clk) begin
             ctl[i] <= d; blocking[i] <= d; second[i] <= d; whole[i] <= d; delayed[i] <= d;
             forced[i] <= d; monitored[i] <= d; loaded[i] <= d; passed[i] <= d;
             by_ref[i] <= d; oversized[i] <= d; reals[i] <= 1.0; filled[i] <= d;
             memory[i] <= {d, d};
           end
           initial blocking[0] = 4'd0;
           always @(posedge clk) second[0] <= 4'd1;
           always @(negedge clk) whole <= source_array;
           always @(negedge clk) delayed[1] <= #1 4'd1;
           initial begin #5 force forced[0] = 4'd1; #5 release forced[0]; end
           initial $monitor(\"%0d\", monitored[1]);
           initial $readmemh(\"none.hex\", loaded);
           initial put(passed);
           initial #3 bump(by_ref[2]);
           initial filled = '{default: 4'd1};
         endmodule";
    assert_eq!(element_shadowed(source), names(&["tb.ctl"]));
}

#[test]
fn model_wide_consumers_keep_every_element_record() {
    let source = "module tb; logic clk; logic [3:0] d; int i; logic [3:0] m [0:3];
           initial $dumpvars;
           always_ff @(posedge clk) m[i] <= d;
         endmodule";
    // The default dump writes end-of-step values (S47-D14).
    let tasks = CodegenOptions {
        wave_tasks: true,
        ..Default::default()
    };
    assert_eq!(element_shadowed_with(source, &tasks), names(&["tb.m"]));
    let deltas = CodegenOptions {
        wave_tasks: true,
        wave_deltas: true,
        ..Default::default()
    };
    assert_eq!(element_shadowed_with(source, &deltas), Vec::<String>::new());
    let vpi = CodegenOptions {
        vpi: true,
        ..Default::default()
    };
    assert_eq!(element_shadowed_with(source, &vpi), Vec::<String>::new());
}

#[test]
fn a_virtual_interface_member_array_keeps_the_records() {
    let source = "interface bus(input logic clk); logic [3:0] mem [0:1]; int i;
           always_ff @(posedge clk) mem[i] <= mem[i] + 4'd1;
         endinterface
         module tb; logic clk; int i; logic [3:0] ctl [0:1]; bus b(clk);
           virtual bus vb;
           always_ff @(posedge clk) ctl[i] <= ctl[i] + 4'd1;
           initial begin vb = b; #1 $display(\"%0d\", vb.mem[0]); end
         endmodule";
    assert_eq!(element_shadowed(source), names(&["tb.ctl"]));
}

/// Cells of one array that different procedures update, each at a constant
/// index: a generate loop's stages, a 300-cell array past the table threshold,
/// a cell two procedures update (it alone keeps its record), and a cell a
/// combinational procedure stores (no shadow, the other cells keep theirs).
/// A run-time index, a whole-array store or a monitored array keeps the
/// records of every cell.
#[test]
fn constant_cells_of_different_procedures_keep_shadows_of_their_own() {
    let source = "module tb; logic clk; logic [3:0] d; int i;
           logic [3:0] stages [0:3]; logic [3:0] big [0:299]; logic [3:0] shared [0:3];
           logic [3:0] runtime [0:3]; logic [3:0] whole [0:3]; logic [3:0] src [0:3];
           logic [3:0] monitored [0:3]; logic [3:0] read_whole [0:1]; logic [3:0] one [0:3];
           always_comb stages[0] = d;
           for (genvar j = 1; j < 4; j++) begin : g
             always_ff @(posedge clk) stages[j] <= stages[j-1];
           end
           always_ff @(posedge clk) big[299] <= d;
           always_ff @(posedge clk) big[5] <= d;
           always @(posedge clk) begin shared[1] <= d; shared[2] <= d; end
           always @(negedge clk) shared[2] <= d;
           always @(posedge clk) runtime[1] <= d;
           always @(negedge clk) runtime[i] <= d;
           always @(posedge clk) whole[1] <= d;
           always @(negedge clk) whole = src;
           always_ff @(posedge clk) monitored[0] <= d;
           always_ff @(negedge clk) monitored[1] <= d;
           initial $monitor(\"%0d\", monitored[1]);
           always_ff @(posedge clk) read_whole[0] <= d;
           always_ff @(negedge clk) read_whole[1] <= d;
           always @(negedge clk) $display(\"%p\", read_whole);
           always_ff @(posedge clk) begin one[0] <= d; one[2] <= d; end
         endmodule";
    assert_eq!(
        cell_shadows(source),
        [
            ("tb.big".to_owned(), Some(vec![5, 299])),
            ("tb.one".to_owned(), None),
            ("tb.read_whole".to_owned(), Some(vec![0, 1])),
            ("tb.shared".to_owned(), Some(vec![1])),
            ("tb.stages".to_owned(), Some(vec![1, 2, 3])),
        ]
    );
}

#[test]
fn model_wide_consumers_keep_every_constant_cell_record() {
    let source = "module tb; logic clk; logic [3:0] d; logic [3:0] m [0:1];
           initial $dumpvars;
           always_ff @(posedge clk) m[0] <= d;
           always_ff @(negedge clk) m[1] <= d;
         endmodule";
    let tasks = CodegenOptions {
        wave_tasks: true,
        ..Default::default()
    };
    assert_eq!(element_shadowed_with(source, &tasks), names(&["tb.m"]));
    for options in [
        CodegenOptions {
            wave_tasks: true,
            wave_deltas: true,
            ..Default::default()
        },
        CodegenOptions {
            vpi: true,
            ..Default::default()
        },
    ] {
        assert_eq!(
            element_shadowed_with(source, &options),
            Vec::<String>::new()
        );
    }
}
