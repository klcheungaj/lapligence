use std::collections::BTreeMap;

use super::*;
use crate::core::db::Db;
use crate::sim::codegen::CodegenOptions;

/// The model of `source` (top `tb`) lowered with `options`.
fn lowered(source: &str, options: &CodegenOptions) -> IrModel {
    let compiled = crate::core::compile::compile_sources_checked(
        &[crate::core::compile::OwnedSource::compilation_unit(
            "plain_groups.sv",
            source,
        )],
        &crate::core::compile::CompileOpts {
            top: Some("tb".to_owned()),
            ..Default::default()
        },
    )
    .unwrap();
    let database = Db::from_slang(&compiled.snapshot).unwrap();
    super::super::lower_model(&database, options).unwrap().model
}

/// The dotted name of each group of `model`: the least nested, then
/// shortest, source name of a signal with a driver slot or a view in it.
fn group_names(model: &IrModel) -> Vec<String> {
    let mut names = vec![None::<String>; model.net_groups.len()];
    for signal in &model.signals {
        let Some(name) = signal.hdl_name.as_deref() else {
            continue;
        };
        let name = name.replace('\u{1f}', ".");
        let groups = signal
            .net_driver
            .map(|(group, _)| group)
            .into_iter()
            .chain(signal.net_alias.iter().map(|binding| binding.group));
        let rank = |name: &str| (name.matches('.').count(), name.len());
        for group in groups {
            let entry = &mut names[group];
            if entry
                .as_ref()
                .is_none_or(|old| (rank(&name), &name) < (rank(old), old))
            {
                *entry = Some(name.clone());
            }
        }
    }
    // A net split into groups by a port that reads some of its bits names
    // each of them: the second one is `name#2`, and so on.
    let mut seen = HashMap::<String, usize>::new();
    names
        .into_iter()
        .enumerate()
        .map(|(group, name)| {
            let name = name.unwrap_or_else(|| format!("#{group}"));
            let count = seen.entry(name.clone()).or_default();
            *count += 1;
            match *count {
                1 => name,
                count => format!("{name}#{count}"),
            }
        })
        .collect()
}

/// The decision of each group of `model` by its name, recomputed from the
/// model, with whether the lowering made the group plain.
fn decisions(model: &IrModel) -> BTreeMap<String, (Result<(), Kept>, bool)> {
    let names = group_names(model);
    plain_group_decisions(model, true)
        .into_iter()
        .zip(&model.net_groups)
        .zip(names)
        .map(|((decision, group), name)| (name, (decision, group.plain)))
        .collect()
}

const SHAPES: &str = r#"
module child(input logic [3:0] i, output wire [3:0] o);
  assign o = ~i;
endmodule
module pass (input wire [3:0] i, output wire [3:0] o);
  assign o = i;
endmodule
module tb;
  logic [7:0] a;
  logic en;
  // Plain: disjoint slices of assignments, a generate loop, port links,
  // gates, and a driver that turns its slice off.
  wire [7:0] slices;
  assign slices[3:0] = a[3:0];
  assign slices[7:4] = a[7:4];
  wire [7:0] generated;
  for (genvar k = 0; k < 8; k++) begin : g
    assign generated[k] = a[7 - k];
  end
  wire [7:0] ports;
  child c0(.i(a[3:0]), .o(ports[3:0]));
  child c1(.i(a[7:4]), .o(ports[7:4]));
  wire [1:0] gated;
  buf b0(gated[0], a[0]);
  not b1(gated[1], a[1]);
  wire [3:0] released;
  assign released[1:0] = en ? a[1:0] : 2'bz;
  assign released[3:2] = a[3:2];
  // A port reading bits of two parts splits the net into two groups, each
  // with a slot for both drivers.
  wire [7:0] viewed;
  assign viewed[3:0] = a[3:0];
  assign viewed[7:4] = a[7:4];
  pass v0(.i(viewed[5:2]), .o());
  // Kept, one reason each.
  tri0 [1:0] pulled;
  assign pulled[0] = a[0];
  assign pulled[1] = a[1];
  wire [1:0] #1 delayed;
  assign delayed[0] = a[0];
  assign delayed[1] = a[1];
  wire [1:0] switched;
  wire other;
  assign switched[0] = a[0];
  assign switched[1] = a[1];
  tran t(switched[0], other);
  wire [1:0] shown;
  assign shown[0] = a[0];
  assign shown[1] = a[1];
  wire [1:0] forced;
  assign forced[0] = a[0];
  assign forced[1] = a[1];
  wire [1:0] tasked;
  assign tasked[0] = a[0];
  assign tasked[1] = a[1];
  task force_tasked;
    force tasked[1] = 1'b0;
  endtask
  wire [1:0] forked;
  assign forked[0] = a[0];
  assign forked[1] = a[1];
  wire [3:0] port_forced;
  child c2(.i(a[3:0]), .o(port_forced));
  wire [1:0] inertial;
  assign #1 inertial[0] = a[0];
  assign inertial[1] = a[1];
  wire [1:0] soft;
  assign (weak0, weak1) soft[0] = a[0];
  assign soft[1] = a[1];
  wire [3:0] split;
  assign {split[3], split[0]} = a[1:0];
  assign {split[2], split[1]} = a[3:2];
  wire [1:0] constant_z;
  assign constant_z[0] = 1'bz;
  assign constant_z[1] = a[1];
  wire [1:0] overlap;
  assign overlap = a[1:0];
  assign overlap[0] = a[2];
  wire [1:0] undriven;
  assign undriven[0] = a[0];
  wire [1:0] tied;
  assign tied[0] = 1'b1;
  assign tied[1] = a[1];
  wire [1:0] clocked;
  assign clocked[0] = a[0];
  assign clocked[1] = a[1];
  clocking cb @(posedge en);
    output clocked;
  endclocking
  initial cb.clocked <= 2'b01;
  initial begin
    $display("%v", shown);
    force forced[0] = 1'b1;
    force_tasked;
    fork
      release forked;
    join
    force c2.o[2] = 1'b1;
  end
endmodule
"#;

#[test]
fn every_rejection_reason_and_the_accepted_shapes() {
    let model = lowered(SHAPES, &CodegenOptions::default());
    let found = decisions(&model);
    // The decision from the model, and whether the lowering made the group
    // plain.
    let kept = |reason| (Err(reason), false);
    let expected = [
        ("tb.slices", (Ok(()), true)),
        ("tb.generated", (Ok(()), true)),
        ("tb.ports", (Ok(()), true)),
        ("tb.gated", (Ok(()), true)),
        ("tb.released", (Ok(()), true)),
        ("tb.viewed", (Ok(()), true)),
        ("tb.viewed#2", (Ok(()), true)),
        // One slot per part of a concatenation target.
        ("tb.split", (Ok(()), true)),
        ("tb.tied", (Ok(()), true)),
        ("tb.pulled", kept(Kept::Kind)),
        ("tb.delayed", kept(Kept::Delay)),
        ("tb.switched", kept(Kept::Structure)),
        ("tb.other", kept(Kept::Structure)),
        ("tb.shown", kept(Kept::Strength)),
        // A force or release wherever it stands: a process, a task, a fork.
        ("tb.forced", kept(Kept::Forced)),
        ("tb.tasked", kept(Kept::Forced)),
        ("tb.forked", kept(Kept::Forced)),
        // Named by the child's port, which shares the net (A21-D2).
        ("tb.c2.o", kept(Kept::Forced)),
        ("tb.inertial", kept(Kept::Writer)),
        ("tb.soft", kept(Kept::Weak)),
        ("tb.constant_z", kept(Kept::ConstantZ)),
        ("tb.overlap", kept(Kept::Overlap)),
        ("tb.undriven", kept(Kept::Undriven)),
        // A clocking drive, a procedural write.
        ("tb.clocked", kept(Kept::Writer)),
    ];
    for (name, decision) in expected {
        assert_eq!(found.get(name), Some(&decision), "{name}: {found:?}");
    }
}

#[test]
fn a_model_that_keeps_the_vpi_catalog_has_no_plain_group() {
    let options = CodegenOptions {
        vpi: true,
        ..Default::default()
    };
    let model = lowered(SHAPES, &options);
    assert!(model.net_groups.iter().any(|group| group.width == 8));
    assert!(model.net_groups.iter().all(|group| !group.plain));
    assert!(plain_group_decisions(&model, false)
        .iter()
        .all(|decision| *decision == Err(Kept::Disabled)));
}

#[test]
fn coverage_finds_overlaps_and_gaps() {
    assert_eq!(coverage(&[vec![(0, 3)], vec![(4, 7)]], 8), Ok(()));
    assert_eq!(coverage(&[vec![(4, 7)], vec![(0, 3)]], 8), Ok(()));
    assert_eq!(coverage(&[vec![(0, 0), (2, 3)], vec![(1, 1)]], 4), Ok(()));
    assert_eq!(
        coverage(&[vec![(0, 3)], vec![(3, 7)]], 8),
        Err(Kept::Overlap)
    );
    assert_eq!(
        coverage(&[vec![(0, 3)], vec![(0, 3)]], 4),
        Err(Kept::Overlap)
    );
    assert_eq!(coverage(&[vec![(0, 2)]], 4), Err(Kept::Undriven));
    assert_eq!(
        coverage(&[vec![(0, 1)], vec![(3, 3)]], 4),
        Err(Kept::Undriven)
    );
    assert_eq!(coverage(&[], 2), Err(Kept::Undriven));
}

#[test]
fn the_first_reason_in_order_is_kept() {
    let mut drives = Drives::default();
    drives.keep(Kept::Overlap);
    drives.keep(Kept::Weak);
    drives.keep(Kept::ConstantZ);
    assert_eq!(drives.kept, Some(Kept::Weak));
    drives.keep(Kept::Kind);
    assert_eq!(drives.kept, Some(Kept::Kind));
}

/// The model of [`SHAPES`] with every slot-signal write of group `name`
/// changed by `change`, and that group's decision.
fn mutated(name: &str, change: impl Fn(&mut IrLhs, &HashSet<usize>)) -> Result<(), Kept> {
    let mut model = lowered(SHAPES, &CodegenOptions::default());
    let group = group_names(&model)
        .iter()
        .position(|found| found == name)
        .unwrap();
    let slots = model
        .signals
        .iter()
        .enumerate()
        .filter(|(_, signal)| signal.net_driver.is_some_and(|(owner, _)| owner == group))
        .map(|(index, _)| index)
        .collect::<HashSet<_>>();
    let mut changed = false;
    for process in &mut model.processes {
        for statement in &mut process.body {
            if let IrStmt::Assign { lhs, .. } = statement {
                let before = format!("{lhs:?}");
                change(lhs, &slots);
                changed |= before != format!("{lhs:?}");
            }
        }
    }
    assert!(changed, "{name}: nothing to change");
    plain_group_decisions(&model, true)[group]
}

#[test]
fn a_slot_written_through_two_ranges_keeps_its_group() {
    // `{split[3], split[0]}` writes one slot per part; one slot for both
    // parts would keep only the last range written.
    let decision = mutated("tb.split", |lhs, slots| {
        if let IrLhs::Stream { parts, .. } = lhs {
            let first = parts.iter().find_map(|(part, _)| match part {
                IrLhs::Bit(signal, ..) if slots.contains(signal) => Some(*signal),
                _ => None,
            });
            for (part, _) in parts.iter_mut() {
                if let (IrLhs::Bit(signal, ..), Some(first)) = (part, first) {
                    *signal = first;
                }
            }
        }
    });
    assert_eq!(decision, Err(Kept::Ranges));
}

#[test]
fn a_write_position_that_is_no_constant_keeps_its_group() {
    let decision = mutated("tb.generated", |lhs, slots| {
        if let IrLhs::Bit(signal, index, _) = lhs {
            if slots.contains(signal) {
                **index = crate::sim::ir::IrExpr::new(
                    crate::sim::ir::IrExprKind::SigRead(0),
                    8,
                    false,
                    None,
                );
            }
        }
    });
    assert_eq!(decision, Err(Kept::Dynamic));
}

/// A synchronous drive through a virtual interface handle, issued by a
/// class method: its target is chosen when the drive issues, so the
/// lowering builds it from the clocking variable of each instance the
/// handle may name, not from an lvalue of the source.
const VIRTUAL_DRIVES: &str = r#"
interface bus_if (input bit clk);
  logic [3:0] d = 4'h0;
  wire [3:0] c;
  assign c[1:0] = d[1:0];
  assign c[3:2] = d[3:2];
  wire [3:0] quiet;
  assign quiet[1:0] = d[1:0];
  assign quiet[3:2] = d[3:2];
  clocking sb @(posedge clk);
    inout c;
  endclocking
endinterface
class driver;
  virtual bus_if bus;
  function new(virtual bus_if bus);
    this.bus = bus;
  endfunction
  task put(logic [3:0] x);
    bus.sb.c <= x;
  endtask
endclass
module tb;
  bit clk;
  bus_if b1 (clk);
  driver dr;
  initial begin
    dr = new(b1);
    dr.put(4'h5);
  end
endmodule
"#;

#[test]
fn a_clocking_drive_through_a_virtual_interface_keeps_its_group() {
    let model = lowered(VIRTUAL_DRIVES, &CodegenOptions::default());
    let found = decisions(&model);
    assert_eq!(
        found.get("tb.b1.c"),
        Some(&(Err(Kept::Writer), false)),
        "{found:?}"
    );
    // The storage walk counts every member of an interface instance that a
    // virtual interface may name as written, since an access through the
    // handle names no signal: `quiet` keeps its slots too.
    assert_eq!(
        found.get("tb.b1.quiet"),
        Some(&(Err(Kept::Writer), false)),
        "{found:?}"
    );
    // Without the interface members, the drive alone keeps `c`.
    let mut model = model;
    model.virtual_interfaces.clear();
    let found = decisions(&model);
    assert_eq!(
        found.get("tb.b1.c").map(|found| found.0),
        Some(Err(Kept::Writer))
    );
    assert_eq!(found.get("tb.b1.quiet").map(|found| found.0), Some(Ok(())));
}

#[test]
fn a_slot_written_by_two_drivers_keeps_its_group() {
    // The second driver of `slices` writes the first one's slot.
    let decision = mutated("tb.slices", |lhs, slots| {
        if let IrLhs::Part(signal, 7, 4, _) = lhs {
            if let Some(other) = slots.iter().find(|slot| **slot != *signal) {
                if slots.contains(signal) {
                    *signal = *other;
                }
            }
        }
    });
    assert_eq!(decision, Err(Kept::Writer));
}
