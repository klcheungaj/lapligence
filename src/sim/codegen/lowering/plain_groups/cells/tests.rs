use super::*;
use crate::core::db::Db;
use crate::sim::codegen::CodegenOptions;
use crate::sim::ir::IrDependency;

/// The model of `source` (top `tb`) lowered with the default options.
fn lowered(source: &str) -> IrModel {
    let compiled = crate::core::compile::compile_sources_checked(
        &[crate::core::compile::OwnedSource::compilation_unit(
            "plain_cells.sv",
            source,
        )],
        &crate::core::compile::CompileOpts {
            top: Some("tb".to_owned()),
            ..Default::default()
        },
    )
    .unwrap();
    let database = Db::from_slang(&compiled.snapshot).unwrap();
    super::super::super::lower_model(&database, &CodegenOptions::default())
        .unwrap()
        .model
}

/// The stored cells of the array named `name`, ascending.
fn stored(model: &IrModel, name: &str) -> Vec<u64> {
    let array = model
        .arrays
        .iter()
        .find(|array| array.hdl_name.replace('\u{1f}', ".") == name)
        .unwrap();
    array
        .net
        .iter()
        .flat_map(|net| &net.stored)
        .map(|(element, _)| *element)
        .collect()
}

/// The signal named `name` (dotted).
fn signal<'m>(model: &'m IrModel, name: &str) -> &'m crate::sim::ir::IrSignal {
    model
        .signals
        .iter()
        .find(|signal| {
            signal
                .hdl_name
                .as_deref()
                .is_some_and(|hdl| hdl.replace('\u{1f}', ".") == name)
        })
        .unwrap()
}

const CHAIN: &str = r#"
module stage(input wire [7:0] a, output logic [7:0] b);
  always_comb b = a + 8'd1;
endmodule
module tb;
  logic [7:0] s = 0;
  wire [7:0] x[4];
  assign x[0] = s;
  for (genvar i = 0; i < 3; i++) begin : g
    stage u(.a(x[i]), .b(x[i + 1]));
  end
  initial begin
    #1 s = 8'd5;
    #1 $display("%h %h", x[3], x[s[1:0]]);
  end
endmodule
"#;

#[test]
fn cells_of_a_chain_through_ports_store_their_groups() {
    let model = lowered(CHAIN);
    assert_eq!(stored(&model, "tb.x"), vec![0, 1, 2, 3]);
    let array = model
        .arrays
        .iter()
        .find(|array| array.hdl_name.ends_with('x'))
        .unwrap();
    assert!(array.net_elements.is_empty());
    for group in &model.net_groups {
        assert!(
            group.plain && group.stored_cell.is_some(),
            "{}",
            group.c_name
        );
    }
    // The formal reads the cell as an alias of it, and no signal is bound
    // to a group any longer.
    let formal = signal(&model, "tb.g[1].u.a");
    assert_eq!(formal.c_name, format!("{}[1]", array.c_name));
    assert!(formal.alias.is_some() && formal.net_alias.is_empty());
    assert!(model
        .signals
        .iter()
        .all(|signal| signal.net_driver.is_none() && signal.net_alias.is_empty()));
    // Every dependency names the cell, none a view or a group.
    let mut names = Vec::new();
    for process in &model.processes {
        if let crate::sim::ir::IrShape::SensLoop { reads } = &process.shape {
            for read in reads {
                if let IrDependency::Scalar(name) = read {
                    names.push(name.clone());
                }
            }
        }
    }
    assert!(names.contains(&formal.c_name), "{names:?}");
    assert!(
        names
            .iter()
            .all(|name| !name.starts_with("llg_net_alias_") && !name.contains(".resolved")),
        "{names:?}"
    );
}

#[test]
fn cells_a_group_needs_keep_it() {
    let source = r#"
module signed_in(input wire signed [7:0] a, output logic signed [7:0] b);
  always_comb b = a >>> 1;
endmodule
module tb;
  logic [7:0] s = 0;
  wire [7:0] y[6];
  logic signed [7:0] r;
  assign y[0] = s;
  assign y[1] = s + 8'd1;
  assign y[2] = s + 8'd2;
  assign y[3][3:0] = s[7:4];
  assign y[3][7:4] = s[3:0];
  assign y[4] = s + 8'd4;
  signed_in u(.a(y[2]), .b(r));
  initial begin
    #1 $display("%v %h %h", y[1][0], y[3], r);
    force y[4] = 8'h11;
    #1 release y[4];
  end
endmodule
"#;
    let model = lowered(source);
    // y[1] has a strength reader, y[2] a signed formal, y[3] two groups (one
    // per driven part, neither the whole cell), y[4] a force, y[5] no
    // driver: only y[0] is stored.
    assert_eq!(stored(&model, "tb.y"), vec![0]);
    let kept = model
        .net_groups
        .iter()
        .filter(|group| group.stored_cell.is_none())
        .count();
    assert_eq!(kept, 5);
}

#[test]
fn cells_of_an_array_with_a_sampled_image_keep_their_groups() {
    let source = r#"
module tb;
  logic clk = 1'b0;
  logic [7:0] s = 0;
  wire [7:0] w[2];
  wire [7:0] u[2];
  assign w[0] = s;
  assign w[1] = ~s;
  assign u[0] = s;
  assign u[1] = ~s;
  always #5 clk = ~clk;
  always @(posedge clk) $display("%h %h %h", $sampled(w[1]), u[0], u[1]);
endmodule
"#;
    let model = lowered(source);
    assert!(stored(&model, "tb.w").is_empty());
    assert_eq!(stored(&model, "tb.u"), vec![0, 1]);
}

#[test]
fn a_model_with_the_vpi_catalog_stores_no_cell() {
    let compiled = crate::core::compile::compile_sources_checked(
        &[crate::core::compile::OwnedSource::compilation_unit(
            "plain_cells.sv",
            CHAIN,
        )],
        &crate::core::compile::CompileOpts {
            top: Some("tb".to_owned()),
            ..Default::default()
        },
    )
    .unwrap();
    let database = Db::from_slang(&compiled.snapshot).unwrap();
    let options = CodegenOptions {
        vpi: true,
        ..Default::default()
    };
    let model = super::super::super::lower_model(&database, &options)
        .unwrap()
        .model;
    assert!(stored(&model, "tb.x").is_empty());
}
