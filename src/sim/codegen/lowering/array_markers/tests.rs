use crate::core::db::Db;
use crate::sim::codegen::CodegenOptions;

/// The dotted names of the arrays of `source` (top `tb`) that keep a
/// contents marker in the optimized model, and of those with waits on single
/// cells, each sorted.
fn flagged(source: &str) -> (Vec<String>, Vec<String>) {
    let compiled = crate::core::compile::compile_sources_checked(
        &[crate::core::compile::OwnedSource::compilation_unit(
            "array_markers.sv",
            source,
        )],
        &crate::core::compile::CompileOpts {
            top: Some("tb".to_owned()),
            ..Default::default()
        },
    )
    .unwrap();
    let database = Db::from_slang(&compiled.snapshot).unwrap();
    let options = CodegenOptions::default();
    let model = super::super::lower_model(&database, &options)
        .unwrap()
        .model;
    let mut execution =
        crate::sim::execution::ExecutionModel::lower_with_options(model, options.execution)
            .unwrap();
    crate::sim::opt::run(&mut execution, &options.optimization).unwrap();
    let (model, processes) = execution.optimization_parts();
    super::mark_contents_markers(model, Some(&*processes), std::iter::empty());
    let names = |flag: fn(&crate::sim::ir::IrArray) -> bool| {
        let mut names = model
            .arrays
            .iter()
            .filter(|array| flag(array))
            .map(|array| array.hdl_name.replace('\u{1f}', "."))
            .collect::<Vec<_>>();
        names.sort();
        names
    };
    (
        names(|array| array.contents_marker),
        names(|array| array.cell_waits),
    )
}

fn marked(source: &str) -> Vec<String> {
    flagged(source).0
}

#[test]
fn readers_at_constant_indices_need_no_marker() {
    let names = marked(
        "module tb;
  logic [7:0] xs [4];
  logic [7:0] a, b;
  assign a = xs[2];
  always_comb b = xs[3] + xs[0];
  always @(xs[1]) $display(xs[1]);
  initial begin
    wait (xs[0] == 8'd1);
    $monitor(xs[2]);
    force a = xs[1];
    #1 xs[0] = 1;
  end
endmodule
",
    );
    assert!(names.is_empty(), "{names:?}");
}

#[test]
fn readers_of_the_array_as_a_whole_keep_the_marker() {
    let names = marked(
        "module tb;
  logic [7:0] comb [4], waited [4], forced [4], monitored [4], whole [4], quiet [4];
  logic [7:0] ys [4];
  int i;
  logic [7:0] a, b, c;
  logic same;
  always_comb a = comb[i];
  always @(waited[i]) $display(i);
  assign same = whole == ys;
  initial begin
    force b = forced[i];
    $monitor(monitored[i]);
    quiet[i] = 1;
    c = quiet[2];
  end
endmodule
",
    );
    assert_eq!(
        names,
        [
            "tb.comb",
            "tb.forced",
            "tb.monitored",
            "tb.waited",
            "tb.whole",
            "tb.ys"
        ]
    );
}

#[test]
fn arrays_a_virtual_interface_binds_keep_the_marker() {
    let names = marked(
        "interface bus;
  logic [7:0] regs [4];
endinterface
module tb;
  bus b();
  logic [7:0] local_cells [4];
  virtual bus v;
  initial begin
    v = b;
    v.regs[1] = 8'd3;
    local_cells[0] = v.regs[1];
  end
endmodule
",
    );
    assert_eq!(names, ["tb.b.regs"]);
}

/// Constant-index readers mark the array's cells as waited one by one; an
/// array read only at a run-time index or as a whole has no such waits, and
/// a virtual interface may wait on any cell of the arrays it binds.
#[test]
fn single_cell_waits_are_flagged() {
    let (_, cells) = flagged(
        "interface bus;
  logic [7:0] regs [4];
endinterface
module tb;
  bus b();
  virtual bus v;
  logic [7:0] member [4], waited [4], forced [4], indexed [4], unread [4];
  logic [7:0] a, f;
  int i;
  assign a = member[1];
  always @(waited[2]) $display(waited[2]);
  always @(indexed[i]) $display(i);
  initial begin
    v = b;
    v.regs[1] = 8'd3;
    force f = forced[0];
    unread[1] = v.regs[1];
  end
endmodule
",
    );
    assert!(
        cells.contains(&"tb.member".to_owned())
            && cells.contains(&"tb.waited".to_owned())
            && cells.contains(&"tb.forced".to_owned())
            && cells.contains(&"tb.b.regs".to_owned())
            && !cells.contains(&"tb.indexed".to_owned())
            && !cells.contains(&"tb.unread".to_owned()),
        "{cells:?}"
    );
}
