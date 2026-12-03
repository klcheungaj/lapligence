//! `multi-driver` — signals driven by more than one source.
//!
//! A signal's drivers are counted as: each process that assigns it anywhere
//! in its body (blocking or non-blocking, counted once per process), each
//! continuous assignment whose LHS base is the signal, and each port link
//! that drives it (input ports drive the child-side signal, output ports
//! drive the parent-side signal).  More than one driver for a net or variable
//! is a Warning, unless the drivers drive disjoint constant bits or unpacked
//! elements (continuous assignments such as `assign w[0] = ...`, port links
//! such as `.p(v[3])` or `.p(w[1])` on an unpacked `w`, and processes that
//! write `q[g]` for a different genvar `g` each).  A process drives the
//! longest static prefixes of its targets (IEEE 1800-2009 11.5.3: the
//! constant selects of each target, the whole signal from the first select
//! read at run time), all of them as one driver, so two processes overlap
//! only where those prefixes share a bit.  A checker procedure is a driver
//! per assignment: the Single Assignment Rule keeps its targets disjoint
//! (17.7.1).  A member array counts per variable, because its node belongs
//! to the record type: `a.m[i]` and `b.m[i]` drive different objects.  A
//! port link to a member is not counted.

use std::collections::HashMap;

use crate::core::db::{Db, NodeId, NodeKind, StmtKind};
use crate::core::lint::rules::analysis::{
    collect_element_writes, driven_bit_interval, holding_scope_path, port_link_drivers,
    DrivenRegion, ElementWrite,
};
use crate::core::lint::{LintCtx, LintDiag, LintRule, LintSeverity};

/// Warns about signals with more than one driver.
pub struct MultiDriverRule;

impl LintRule for MultiDriverRule {
    fn id(&self) -> &'static str {
        "multi-driver"
    }

    fn description(&self) -> &'static str {
        "flags signals driven by more than one source (processes, continuous assigns, port links)"
    }

    fn check(&self, ctx: &LintCtx<'_>) -> Vec<LintDiag> {
        let db = ctx.db;
        let mut drivers: HashMap<(NodeId, Vec<String>), Vec<Driven>> = HashMap::new();
        for (signal, bits) in port_link_drivers(db) {
            // A link to a member names the declaration every variable of the
            // record type shares.
            if db.is_record_member(signal) {
                continue;
            }
            drivers
                .entry((signal, Vec::new()))
                .or_default()
                .push(bits.map(|region| vec![region]));
        }
        for &id in ctx.nodes() {
            match db.node_kind(id) {
                NodeKind::Process { .. } if in_checker(db, id) => {
                    for assignment in assignments(db, id) {
                        add_driver(db, collect_element_writes(db, assignment), &mut drivers);
                    }
                }
                NodeKind::Process { .. } | NodeKind::ContAssign { .. } => {
                    add_driver(db, collect_element_writes(db, id), &mut drivers);
                }
                _ => {}
            }
        }
        // Drivers of disjoint constant bit ranges (`assign n[0] = ...` and
        // `.y(n[1])`) do not drive the same bits.
        drivers.retain(|_, bits| bits.len() > 1 && drivers_overlap(bits));
        let mut signals: Vec<(NodeId, Vec<String>)> = drivers.keys().cloned().collect();
        signals.sort_by(|a, b| (a.0 .0, &a.1).cmp(&(b.0 .0, &b.1)));
        signals
            .into_iter()
            .map(|key| {
                let node = db.node(key.0);
                let mut name = node.name.clone();
                for member in &key.1 {
                    name.push('.');
                    name.push_str(member);
                }
                LintDiag {
                    rule: "multi-driver".to_string(),
                    logical: None,
                    severity: LintSeverity::Warning,
                    file: node.file().map(str::to_owned),
                    line: node.line,
                    col: node.col,
                    message: format!(
                        "signal `{name}` in `{}` has {} drivers",
                        holding_scope_path(db, key.0),
                        drivers[&key].len()
                    ),
                }
            })
            .collect()
    }
}

/// Whether `node` belongs to a checker instance: its innermost enclosing
/// instance is a checker.
fn in_checker(db: &Db, node: NodeId) -> bool {
    let mut current = db.node(node).parent;
    while let Some(scope) = current {
        if matches!(db.node_kind(scope), NodeKind::ModuleInst { .. }) {
            return db.checker_instance(scope).is_some();
        }
        current = db.node(scope).parent;
    }
    false
}

/// The assignment statements in the body of process `process`.
fn assignments(db: &Db, process: NodeId) -> Vec<NodeId> {
    let mut found = Vec::new();
    let mut stack = vec![process];
    while let Some(node) = stack.pop() {
        if matches!(db.node_kind(node), NodeKind::Stmt(StmtKind::Assign { .. })) {
            found.push(node);
            continue;
        }
        stack.extend(db.walk_children(node));
    }
    found
}

/// The parts of one object that one driver drives: its constant regions,
/// sorted and pairwise disjoint, or `None` for the whole object.
type Driven = Option<Vec<DrivenRegion>>;

/// Add one driver writing `writes`: one entry per object it writes, with the
/// regions of all its targets of that object.
fn add_driver(
    db: &Db,
    writes: Vec<ElementWrite>,
    drivers: &mut HashMap<(NodeId, Vec<String>), Vec<Driven>>,
) {
    let mut objects: HashMap<(NodeId, Vec<String>), Driven> = HashMap::new();
    for write in writes {
        let region = driven_bit_interval(db, write.target, write.signal);
        let driven = objects
            .entry((write.root, write.members))
            .or_insert_with(|| Some(Vec::new()));
        match (driven.as_mut(), region) {
            (Some(regions), Some(region)) => regions.push(region),
            _ => *driven = None,
        }
    }
    for (key, driven) in objects {
        drivers
            .entry(key)
            .or_default()
            .push(driven.and_then(disjoint_regions));
    }
}

/// `regions` of one driver, sorted, with each region another one contains
/// dropped and overlapping bit intervals of the same elements merged, so
/// that no two overlap. `None` (the whole object) when a sub-array region
/// with a bit interval meets a region of its elements, which neither
/// contains.
fn disjoint_regions(mut regions: Vec<DrivenRegion>) -> Option<Vec<DrivenRegion>> {
    regions.sort_unstable();
    let mut disjoint: Vec<DrivenRegion> = Vec::with_capacity(regions.len());
    for region in regions {
        if let Some(last) = disjoint.last_mut().filter(|last| last.overlaps(&region)) {
            // Sorted, `last` has the shorter element path.
            if last.elements == region.elements {
                last.bits = match (last.bits, region.bits) {
                    (Some(left), Some(right)) => Some((left.0, left.1.max(right.1))),
                    _ => None,
                };
            } else if last.bits.is_some() {
                return None;
            }
            continue;
        }
        disjoint.push(region);
    }
    Some(disjoint)
}

/// True when two of the drivers can drive a common bit; a driver without
/// constant regions covers the whole signal. Each driver's regions are
/// disjoint, so sorted together (by elements, a region followed by the
/// regions inside it, and regions of the same elements by their bit
/// intervals' low ends) two drivers overlap exactly when two neighbouring
/// regions of different drivers do.
fn drivers_overlap(drivers: &[Driven]) -> bool {
    let mut regions = Vec::new();
    for (driver, driven) in drivers.iter().enumerate() {
        let Some(driven) = driven else {
            return true;
        };
        regions.extend(driven.iter().map(|region| (region, driver)));
    }
    regions.sort_unstable();
    regions
        .windows(2)
        .any(|pair| pair[0].1 != pair[1].1 && pair[0].0.overlaps(pair[1].0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::lint::rules::tests::{lint_design, rule_diags};

    #[test]
    fn member_arrays_of_two_records_of_one_type_are_separate() {
        let diags = lint_design(
            "module md;\n\
             \x20 typedef struct { string s; int a[2]; int b[2]; } r_t;\n\
             \x20 r_t p, q;\n\
             \x20 int k = 0;\n\
             \x20 initial p.a[k] = 1;\n\
             \x20 initial q.a[k] <= 2;\n\
             \x20 initial p.b[k] = 3;\n\
             endmodule\n",
            "md",
        );
        assert!(rule_diags(&diags, "multi-driver").is_empty(), "{diags:?}");
        assert!(
            rule_diags(&diags, "mixed-assignments").is_empty(),
            "{diags:?}"
        );
    }

    #[test]
    fn port_links_to_members_of_different_elements_are_separate() {
        let diags = lint_design(
            "typedef struct { logic [3:0] lo; logic [3:0] hi[2]; } in_t;\n\
             module ch(output logic [3:0] o, output logic [3:0] row[2]); endmodule\n\
             module md;\n\
             \x20 struct { in_t in[2]; } s;\n\
             \x20 ch c0(.o(s.in[1].lo), .row(s.in[0].hi));\n\
             \x20 ch c1(.o(s.in[0].lo), .row(s.in[1].hi));\n\
             endmodule\n",
            "md",
        );
        assert!(rule_diags(&diags, "multi-driver").is_empty(), "{diags:?}");
    }

    #[test]
    fn one_member_array_driven_from_two_processes_is_reported() {
        let diags = lint_design(
            "module md;\n\
             \x20 typedef struct { string s; int a[2]; } r_t;\n\
             \x20 typedef struct { string n; r_t e[2]; } o_t;\n\
             \x20 r_t p;\n\
             \x20 o_t o;\n\
             \x20 int k = 0;\n\
             \x20 initial p.a[k] = 1;\n\
             \x20 initial p.a[k + 1] = 2;\n\
             \x20 initial o.e[k].a[0] = 1;\n\
             \x20 initial o.e[0].a[k] = 2;\n\
             endmodule\n",
            "md",
        );
        let got = rule_diags(&diags, "multi-driver");
        assert_eq!(got.len(), 2, "{diags:?}");
        assert!(got[0].message.contains("`p.a`"), "{}", got[0].message);
        assert!(got[1].message.contains("`o.e.a`"), "{}", got[1].message);
    }

    #[test]
    fn process_plus_cont_assign_is_two_drivers() {
        let diags = lint_design(
            "module md;\n\
             \x20 logic clk, x, y;\n\
             \x20 always @(posedge clk) x <= 1'b0;\n\
             \x20 assign x = y;\n\
             endmodule\n",
            "md",
        );
        let got = rule_diags(&diags, "multi-driver");
        assert_eq!(got.len(), 1, "one multi-driver finding: {:?}", diags);
        let d = got[0];
        assert_eq!(d.severity, LintSeverity::Warning);
        assert!(d.message.contains("`x`"), "mentions x: {}", d.message);
        assert!(d.message.contains("2 drivers"), "count is 2: {}", d.message);
    }

    #[test]
    fn checker_procedures_driving_disjoint_bits_are_separate_drivers() {
        let source = "checker c(logic a, event clk);\n\
             \x20 bit [2:0] b;\n\
             \x20 always @(clk) b[0] <= a;\n\
             \x20 always @(clk) b[2:1] <= {a, !a};\n\
             \x20 bit [1:0] d;\n\
             \x20 always @(clk) d <= {a, a};\n\
             \x20 always @(clk) d[1] <= a;\n\
             endchecker\n\
             module top;\n  logic clk, x;\n  c u(x, posedge clk);\nendmodule\n";
        let diags = lint_design(source, "top");
        let got = rule_diags(&diags, "multi-driver");
        // `b` has disjoint bits per procedure; `d[1]` is written twice.
        assert_eq!(got.len(), 1, "{:?}", diags);
        assert!(got[0].message.contains("`d`"), "{}", got[0].message);
    }

    #[test]
    fn single_driver_is_quiet() {
        let diags = lint_design(
            "module sd;\n  logic a, b;\n  assign a = b;\nendmodule\n",
            "sd",
        );
        let got = rule_diags(&diags, "multi-driver");
        assert!(got.is_empty(), "no multi-driver findings: {:?}", diags);
    }

    #[test]
    fn port_output_link_counts_as_driver() {
        let diags = lint_design(
            "module child(output wire b);\n  assign b = 1'b0;\nendmodule\n\
             module top;\n  wire out_b;\n  child u0 (.b(out_b));\nendmodule\n",
            "top",
        );
        // out_b is driven by the child's output port only → single driver.
        let got = rule_diags(&diags, "multi-driver");
        assert!(got.is_empty(), "no multi-driver findings: {:?}", diags);

        // Drive out_b from top as well → two drivers.
        let diags2 = lint_design(
            "module child(output wire b);\n  assign b = 1'b0;\nendmodule\n\
             module top;\n  wire out_b;\n  assign out_b = 1'b1;\n\
             \x20 child u0 (.b(out_b));\nendmodule\n",
            "top",
        );
        let got2 = rule_diags(&diags2, "multi-driver");
        assert_eq!(got2.len(), 1, "one multi-driver finding: {:?}", diags2);
        assert!(got2[0].message.contains("out_b"));
    }

    const INVERTER: &str = "module inv(input a, output y);\n  assign y = ~a;\nendmodule\n";

    #[test]
    fn bit_select_port_links_to_disjoint_bits_are_separate_drivers() {
        let source = format!(
            "{INVERTER}module top;\n  wire [3:0] n;\n  logic [3:0] v;\n\
             \x20 assign n[0] = 1'b0;\n\
             \x20 inv g0(.a(n[0]), .y(n[1]));\n\
             \x20 inv g1(.a(n[1]), .y(n[2]));\n\
             \x20 inv g2(n[2], v[3]);\nendmodule\n"
        );
        let diags = lint_design(&source, "top");
        let got = rule_diags(&diags, "multi-driver");
        assert!(got.is_empty(), "disjoint bits: {:?}", diags);
    }

    #[test]
    fn bit_select_port_link_overlapping_another_driver_warns() {
        let source = format!(
            "{INVERTER}module top;\n  wire [3:0] n;\n\
             \x20 assign n[1] = 1'b0;\n\
             \x20 inv g0(.a(n[0]), .y(n[1]));\nendmodule\n"
        );
        let diags = lint_design(&source, "top");
        let got = rule_diags(&diags, "multi-driver");
        assert_eq!(got.len(), 1, "same bit twice: {:?}", diags);
        assert!(got[0].message.contains("`n`") && got[0].message.contains("2 drivers"));

        // A whole-signal driver overlaps every bit-select driver.
        let source = format!(
            "{INVERTER}module top;\n  wire [3:0] n;\n  wire a;\n\
             \x20 assign n = 4'b0;\n\
             \x20 inv g0(.a(a), .y(n[3]));\nendmodule\n"
        );
        let diags = lint_design(&source, "top");
        assert_eq!(
            rule_diags(&diags, "multi-driver").len(),
            1,
            "whole and bit: {:?}",
            diags
        );
    }

    #[test]
    fn output_port_expression_parts_drive_their_bits() {
        let diags = lint_design(
            "module m(.p(r[1:0]), .q(r[3:2]));\n  output logic [3:0] r;\n\
             \x20 initial r = 4'b0110;\nendmodule\n\
             module top;\n  wire [3:0] w;\n\
             \x20 m c(.p(w[1:0]), .q(w[3:2]));\nendmodule\n",
            "top",
        );
        let got = rule_diags(&diags, "multi-driver");
        assert!(
            got.is_empty(),
            "two output parts, disjoint bits: {:?}",
            diags
        );
    }

    #[test]
    fn port_links_to_distinct_unpacked_elements_are_one_driver_each() {
        let diags = lint_design(
            "module inv(input logic a, output wire y);\n  assign y = ~a;\nendmodule\n\
             module inv4(input logic [3:0] a, output wire [3:0] y);\n  assign y = ~a;\nendmodule\n\
             module top;\n  logic d;\n  logic [3:0] d4;\n\
             \x20 wire w [2];\n  wire [3:0] w4 [2];\n  wire [3:0] w2 [2][2];\n  wire [3:0] wb [2];\n\
             \x20 inv g0(.a(d), .y(w[0]));\n  inv g1(.a(d), .y(w[1]));\n\
             \x20 inv4 h0(.a(d4), .y(w4[0]));\n  inv4 h1(.a(d4), .y(w4[1]));\n\
             \x20 inv4 k0(.a(d4), .y(w2[0][1]));\n  inv4 k1(.a(d4), .y(w2[1][1]));\n\
             \x20 inv b0(.a(d), .y(wb[1][0]));\n  inv b1(.a(d), .y(wb[1][1]));\n\
             \x20 assign wb[0] = d4;\nendmodule\n",
            "top",
        );
        let got = rule_diags(&diags, "multi-driver");
        assert!(got.is_empty(), "disjoint elements and bits: {:?}", diags);
    }

    #[test]
    fn continuous_assignments_to_distinct_unpacked_elements_are_one_driver_each() {
        let diags = lint_design(
            "module top;\n  logic [3:0] a, b;\n  wire [3:0] w [2];\n  wire [3:0] v [2][2];\n\
             \x20 wire [3:0] p [2];\n\
             \x20 assign w[0] = a;\n  assign w[1] = b;\n\
             \x20 assign v[0][1] = a;\n  assign v[1][1] = b;\n\
             \x20 assign p[1][1:0] = a[1:0];\n  assign p[1][3:2] = b[3:2];\n  assign p[0] = a;\n\
             \x20 initial begin a = 1; b = 2; end\nendmodule\n",
            "top",
        );
        let got = rule_diags(&diags, "multi-driver");
        assert!(got.is_empty(), "disjoint elements and bits: {:?}", diags);
    }

    #[test]
    fn writes_to_the_same_unpacked_element_warn() {
        let diags = lint_design(
            "module inv4(input logic [3:0] a, output wire [3:0] y);\n  assign y = ~a;\nendmodule\n\
             module top;\n  logic [3:0] a, b;\n  wire [3:0] twice [2];\n  wire [3:0] linked [2];\n\
             \x20 wire [3:0] inner [2];\n  logic [3:0] procs [2];\n\
             \x20 assign twice[1] = a;\n  assign twice[1] = b;\n\
             \x20 assign linked[0] = a;\n  inv4 g(.a(b), .y(linked[0]));\n\
             \x20 assign inner[0] = a;\n  assign inner[0][2] = b[0];\n\
             \x20 always @* procs[0] = a;\n  always @* procs[1] = b;\n\
             \x20 initial begin a = 1; b = 2; end\nendmodule\n",
            "top",
        );
        let mut names: Vec<_> = rule_diags(&diags, "multi-driver")
            .iter()
            .map(|d| d.message.clone())
            .collect();
        names.sort();
        // The processes write different constant elements of `procs`.
        assert_eq!(names.len(), 3, "{:?}", diags);
        assert!(names[0].contains("`inner`"), "{names:?}");
        assert!(names[1].contains("`linked`"), "{names:?}");
        assert!(names[2].contains("`twice`"), "{names:?}");
    }

    #[test]
    fn processes_writing_different_constant_elements_are_one_driver_each() {
        let diags = lint_design(
            "module top #(parameter int N = 4) (input logic clk, input logic [7:0] d [N]);\n\
             \x20 logic [7:0] q [N];\n  logic [7:0] r [N];\n  logic [7:0] p;\n\
             \x20 logic [7:0] m [2][2];\n\
             \x20 always_comb q[0] = d[0];\n\
             \x20 for (genvar g = 1; g < N; g++) begin : stage\n\
             \x20   always_ff @(posedge clk) q[g] <= d[g];\n\
             \x20   always @(posedge clk) begin r[g] <= d[g]; r[g] <= ~d[g]; end\n\
             \x20 end\n\
             \x20 always_ff @(posedge clk) begin p[3:0] <= d[0][3:0]; p[2] <= 1'b0; end\n\
             \x20 always_ff @(posedge clk) p[7:4] <= d[1][7:4];\n\
             \x20 always_ff @(posedge clk) begin m[0][0] <= d[0]; m[1] <= '{d[1], d[2]}; end\n\
             \x20 always_ff @(posedge clk) m[0][1] <= d[3];\n\
             endmodule\n",
            "top",
        );
        let got = rule_diags(&diags, "multi-driver");
        assert!(got.is_empty(), "disjoint static prefixes: {diags:?}");
    }

    #[test]
    fn processes_whose_static_prefixes_share_a_bit_warn() {
        let diags = lint_design(
            "module top (input logic clk, input logic [7:0] d, input logic [1:0] i);\n\
             \x20 logic [7:0] same [4];\n  logic [7:0] runtime [4];\n  logic [7:0] bits;\n\
             \x20 logic [7:0] sub [2][2];\n  logic [7:0] spread [4];\n\
             \x20 for (genvar g = 0; g < 2; g++) begin : stage\n\
             \x20   always_ff @(posedge clk) same[1] <= d;\n\
             \x20 end\n\
             \x20 always_ff @(posedge clk) runtime[i] <= d;\n\
             \x20 always_ff @(posedge clk) runtime[3] <= d;\n\
             \x20 always_ff @(posedge clk) begin bits[1:0] <= d[1:0]; bits[6:4] <= d[6:4]; end\n\
             \x20 always_ff @(posedge clk) bits[3:2] <= d[3:2];\n\
             \x20 always_ff @(posedge clk) bits[7:5] <= d[7:5];\n\
             \x20 always_ff @(posedge clk) sub[1] <= '{d, d};\n\
             \x20 always_ff @(posedge clk) sub[1][0] <= d;\n\
             \x20 always_ff @(posedge clk) begin spread[0] <= d; spread[1] <= d; spread[3] <= d; end\n\
             \x20 always_ff @(posedge clk) spread[2] <= d;\n\
             \x20 always_ff @(posedge clk) spread[3] <= d;\n\
             endmodule\n",
            "top",
        );
        let mut names: Vec<_> = rule_diags(&diags, "multi-driver")
            .iter()
            .map(|d| d.message.clone())
            .collect();
        names.sort();
        assert_eq!(names.len(), 5, "{diags:?}");
        assert!(
            names[0].contains("`bits`") && names[0].contains("3 drivers"),
            "{names:?}"
        );
        assert!(names[1].contains("`runtime`"), "{names:?}");
        assert!(names[2].contains("`same`"), "{names:?}");
        assert!(
            names[3].contains("`spread`") && names[3].contains("3 drivers"),
            "{names:?}"
        );
        assert!(names[4].contains("`sub`"), "{names:?}");
    }

    #[test]
    fn overlapping_unpacked_element_links_still_warn() {
        let diags = lint_design(
            "module inv4(input logic [3:0] a, output wire [3:0] y);\n  assign y = ~a;\nendmodule\n\
             module inv2(input logic [1:0] a, output wire [1:0] y);\n  assign y = ~a;\nendmodule\n\
             module pair(input logic [3:0] a, output wire [3:0] y [2]);\n\
             \x20 assign y[0] = a;\n  assign y[1] = ~a;\nendmodule\n\
             module top;\n  logic [3:0] d4;\n\
             \x20 wire [3:0] same [2];\n  wire [3:0] sub [2][2];\n  wire [3:0] bit_in [2];\n\
             \x20 inv4 s0(.a(d4), .y(same[1]));\n  inv4 s1(.a(d4), .y(same[1]));\n\
             \x20 inv4 u0(.a(d4), .y(sub[1][0]));\n  pair u1(.a(d4), .y(sub[1]));\n\
             \x20 inv4 b0(.a(d4), .y(bit_in[0]));\n  inv2 b1(.a(d4[1:0]), .y(bit_in[0][3:2]));\n\
             endmodule\n",
            "top",
        );
        let mut names: Vec<_> = rule_diags(&diags, "multi-driver")
            .iter()
            .map(|d| d.message.clone())
            .collect();
        names.sort();
        assert_eq!(names.len(), 3, "{:?}", diags);
        assert!(names[0].contains("`bit_in`"), "{names:?}");
        assert!(names[1].contains("`same`"), "{names:?}");
        assert!(names[2].contains("`sub`"), "{names:?}");
    }
}
