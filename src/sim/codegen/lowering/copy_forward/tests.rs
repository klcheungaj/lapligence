use super::{forward_copies, CopyFacts, CopyOutcome};
use crate::sim::ir::{
    IrDependency, IrEdge, IrExpr, IrExprKind, IrLhs, IrModel, IrModelParts, IrProcess,
    IrProcessKind, IrShape, IrSignal, IrStmt, IrType, IrWaitSrc,
};
use crate::sim::opt::walk_stmts_mut;
use crate::sim::semantic::Origin;

/// Signal 1 is the 8-bit source `q` (signal 0 is the clock); a test adds the others.
const Q: usize = 1;

/// The signals of a test model: name and type.
struct Signals(Vec<(String, IrType)>);

impl Signals {
    fn new() -> Self {
        Self(vec![
            ("clk".to_owned(), IrType::packed(1, false).unwrap()),
            ("q".to_owned(), IrType::packed(8, false).unwrap()),
        ])
    }

    /// Add `name` of `width` bits, signed if `signed`; returns its index.
    fn add(&mut self, name: &str, width: u32, signed: bool) -> usize {
        self.0
            .push((name.to_owned(), IrType::packed(width, signed).unwrap()));
        self.0.len() - 1
    }

    fn read(&self, signal: usize) -> IrExpr {
        let ty = &self.0[signal].1;
        IrExpr::new(IrExprKind::SigRead(signal), ty.width(), ty.signed(), None)
    }

    fn dependency(&self, signal: usize) -> IrDependency {
        IrDependency::scalar(self.0[signal].0.clone())
    }

    /// `assign target = value;` of instance `instance`, waiting on `reads`.
    fn copy(&self, target: usize, value: IrExpr, reads: &[usize], instance: u32) -> IrProcess {
        let mut process = IrProcess::new_with_kind_and_writes(
            format!("ca_{}", self.0[target].0),
            format!("top.u{instance}.assign"),
            IrProcessKind::Synthetic,
            IrShape::SensLoop {
                reads: reads
                    .iter()
                    .map(|&signal| self.dependency(signal))
                    .collect(),
            },
            Vec::new(),
            Vec::new(),
            vec![assign(target, value, false)],
            origin(),
        )
        .into_continuous_assignment();
        process.instance = Some(instance);
        process
    }

    /// `always_comb target = source;` of instance 0.
    fn comb(&self, target: usize, source: usize) -> IrProcess {
        let mut process = IrProcess::new_with_kind_and_writes(
            format!("comb_{}", self.0[target].0),
            "top.u0.always_comb".to_owned(),
            IrProcessKind::Comb,
            IrShape::SensLoop {
                reads: vec![self.dependency(source)],
            },
            vec![self.dependency(target)],
            Vec::new(),
            vec![assign(target, self.read(source), false)],
            origin(),
        );
        process.instance = Some(0);
        process
    }

    /// `always @(posedge clk) body` of instance `instance`.
    fn clocked(&self, name: &str, body: Vec<IrStmt>, instance: u32) -> IrProcess {
        let mut statements = vec![IrStmt::WaitEvents {
            specs: vec![(IrWaitSrc::Sig("clk".to_owned()), IrEdge::Posedge)],
            refresh: false,
            gate_at_write: false,
        }];
        statements.extend(body);
        let mut process = IrProcess::new_with_kind_and_writes(
            name.to_owned(),
            format!("top.u{instance}.{name}"),
            IrProcessKind::Always,
            IrShape::Loop,
            Vec::new(),
            Vec::new(),
            statements,
            origin(),
        );
        process.set_armed(true);
        process.instance = Some(instance);
        process
    }

    /// The model of `processes` over these signals, without the VPI catalog.
    fn model(&self, processes: Vec<IrProcess>) -> IrModel {
        let signals = self
            .0
            .iter()
            .map(|(name, ty)| IrSignal::new(name.clone(), None, *ty, None).unwrap())
            .collect();
        let spawns = processes
            .iter()
            .map(|process| process.c_name().to_owned())
            .collect();
        let parts = IrModelParts {
            signals,
            processes,
            spawns,
            ..IrModelParts::default()
        };
        let mut model = IrModel::from_parts("top".into(), 1, parts).unwrap();
        model.vpi_catalog = false;
        model
    }
}

fn origin() -> Origin {
    Origin::Synthetic {
        reason: "copy forwarding test".to_owned(),
    }
}

fn assign(target: usize, rhs: IrExpr, nba: bool) -> IrStmt {
    IrStmt::Assign {
        lhs: IrLhs::Whole(target),
        rhs,
        nba,
    }
}

/// `base[left:right]`.
fn select(base: IrExpr, left: i64, right: i64) -> IrExpr {
    IrExpr::new(
        IrExprKind::PartSel {
            base: Box::new(base),
            left,
            right,
        },
        (left - right + 1) as u32,
        false,
        None,
    )
}

/// The facts of a design that names nothing hierarchically and has no net array.
fn facts(model: &IrModel) -> CopyFacts {
    CopyFacts {
        constant_cells: vec![false; model.arrays.len()],
        observed: vec![false; model.signals.len()],
    }
}

/// The signals the body of the process labelled `label` reads, in order.
fn reads_of(model: &mut IrModel, label: &str) -> Vec<usize> {
    let process = model
        .processes
        .iter_mut()
        .find(|process| process.label == label)
        .expect("process");
    let mut reads = Vec::new();
    walk_stmts_mut(&mut process.body, &mut |expression| {
        if let IrExprKind::SigRead(signal) = expression.kind {
            reads.push(signal);
        }
    });
    reads
}

/// `r <= value;` of a clocked reader: the stored value.
fn stored_value(model: &IrModel, label: &str) -> IrExpr {
    let process = model
        .processes
        .iter()
        .find(|process| process.label == label)
        .expect("process");
    process
        .body
        .iter()
        .find_map(|statement| match statement.unlocated() {
            IrStmt::Assign { rhs, nba: true, .. } => Some(rhs.clone()),
            _ => None,
        })
        .expect("a nonblocking store")
}

/// A chain of copies with a select and a widening collapses into one read of the source with
/// each assignment's conversion, and the copies lose their processes and storage.
#[test]
fn a_chain_of_copies_reads_its_first_storage() {
    let mut signals = Signals::new();
    let w1 = signals.add("w1", 8, false);
    let w2 = signals.add("w2", 4, false);
    let w3 = signals.add("w3", 16, true);
    let r = signals.add("r", 16, true);
    let processes = vec![
        signals.copy(w1, signals.read(Q), &[Q], 0),
        signals.copy(w2, select(signals.read(w1), 3, 0), &[w1], 0),
        signals.copy(w3, signals.read(w2), &[w2], 0),
        signals.clocked("reader", vec![assign(r, signals.read(w3), true)], 0),
    ];
    let mut model = signals.model(processes);
    let facts = facts(&model);
    let outcomes = forward_copies(&mut model, &facts);
    assert_eq!(outcomes, vec![CopyOutcome::Forwarded; 3]);
    assert_eq!(model.processes.len(), 1);
    assert_eq!(model.spawns, vec!["reader".to_owned()]);
    for signal in [w1, w2, w3] {
        assert!(model.signals[signal].omit, "{signal}");
    }
    assert_eq!(reads_of(&mut model, "top.u0.reader"), vec![Q]);
    // w3 holds w2 as a 16-bit signed value: the read keeps that conversion of q[3:0].
    let value = stored_value(&model, "top.u0.reader");
    assert_eq!((value.width, value.signed), (16, true));
    let IrExprKind::Convert { a } = &value.kind else {
        panic!("{value:?}");
    };
    assert!(
        matches!(
            &a.kind,
            IrExprKind::PartSel {
                left: 3,
                right: 0,
                ..
            }
        ),
        "{a:?}"
    );
}

/// A combinational reader of a forwarded copy reads the source and waits on what the copy
/// waited on.
#[test]
fn a_combinational_reader_waits_on_the_source() {
    let mut signals = Signals::new();
    let w = signals.add("w", 8, false);
    let y = signals.add("y", 8, false);
    let processes = vec![
        signals.copy(w, signals.read(Q), &[Q], 0),
        signals.comb(y, w),
    ];
    let mut model = signals.model(processes);
    let facts = facts(&model);
    let outcomes = forward_copies(&mut model, &facts);
    assert_eq!(outcomes, vec![CopyOutcome::Forwarded]);
    let IrShape::SensLoop { reads } = &model.processes[0].shape else {
        panic!("{:?}", model.processes[0].shape);
    };
    assert_eq!(reads, &vec![signals.dependency(Q)]);
    assert_eq!(reads_of(&mut model, "top.u0.always_comb"), vec![Q]);
}

/// Copies that read each other in a cycle keep their targets.
#[test]
fn a_cycle_of_copies_keeps_its_targets() {
    let mut signals = Signals::new();
    let a = signals.add("a", 8, false);
    let b = signals.add("b", 8, false);
    let r = signals.add("r", 8, false);
    let processes = vec![
        signals.copy(a, signals.read(b), &[b], 0),
        signals.copy(b, signals.read(a), &[a], 0),
        signals.clocked("reader", vec![assign(r, signals.read(a), true)], 0),
    ];
    let mut model = signals.model(processes);
    let facts = facts(&model);
    let outcomes = forward_copies(&mut model, &facts);
    assert_eq!(outcomes, vec![CopyOutcome::Loop; 2]);
    assert_eq!(model.processes.len(), 3);
}

/// A process that stores the source with a blocking store and then reads the target would see
/// the target before the copy ran: the copy is kept, and so is a copy of its target.
#[test]
fn a_reader_that_stores_the_source_keeps_the_copy() {
    let mut signals = Signals::new();
    let w = signals.add("w", 8, false);
    let v = signals.add("v", 8, false);
    let r = signals.add("r", 8, false);
    let processes = vec![
        signals.copy(w, signals.read(Q), &[Q], 0),
        signals.copy(v, signals.read(w), &[w], 0),
        signals.clocked(
            "reader",
            vec![
                assign(Q, signals.read(r), false),
                assign(r, signals.read(w), true),
            ],
            0,
        ),
        signals.clocked("other", vec![assign(r, signals.read(v), true)], 0),
    ];
    let mut model = signals.model(processes);
    let facts = facts(&model);
    let outcomes = forward_copies(&mut model, &facts);
    assert_eq!(outcomes, vec![CopyOutcome::Loop, CopyOutcome::Forwarded]);
    // v now reads w, which is kept.
    assert_eq!(reads_of(&mut model, "top.u0.other"), vec![w]);
}

/// Each reason to keep a target, one copy each.
#[test]
fn observed_targets_are_kept() {
    let mut signals = Signals::new();
    let written = signals.add("written", 8, false);
    let shared = signals.add("shared", 8, false);
    let waited = signals.add("waited", 8, false);
    let sensed = signals.add("sensed", 8, false);
    let named = signals.add("named", 8, false);
    let r = signals.add("r", 8, false);
    let mut deferred = IrProcess::new_with_kind_and_writes(
        "deferred".to_owned(),
        "top.u0.deferred".to_owned(),
        IrProcessKind::Always,
        IrShape::SensLoop {
            reads: vec![signals.dependency(sensed)],
        },
        Vec::new(),
        Vec::new(),
        vec![assign(r, signals.read(sensed), false)],
        origin(),
    );
    deferred.instance = Some(0);
    let processes = vec![
        signals.copy(written, signals.read(Q), &[Q], 0),
        signals.copy(shared, signals.read(Q), &[Q], 0),
        signals.copy(waited, signals.read(Q), &[Q], 0),
        signals.copy(sensed, signals.read(Q), &[Q], 0),
        signals.copy(named, signals.read(Q), &[Q], 0),
        signals.clocked("writer", vec![assign(written, signals.read(Q), true)], 0),
        signals.clocked("other", vec![assign(r, signals.read(shared), true)], 1),
        signals.clocked(
            "waiter",
            vec![IrStmt::WaitEvents {
                specs: vec![(IrWaitSrc::Sig("waited".to_owned()), IrEdge::Any)],
                refresh: false,
                gate_at_write: false,
            }],
            0,
        ),
        deferred,
        signals.clocked(
            "named_reader",
            vec![assign(r, signals.read(named), true)],
            0,
        ),
    ];
    let mut model = signals.model(processes);
    let mut facts = facts(&model);
    facts.observed[named] = true;
    let outcomes = forward_copies(&mut model, &facts);
    assert_eq!(
        outcomes,
        vec![
            CopyOutcome::Writers,
            CopyOutcome::OtherInstance,
            CopyOutcome::Waited,
            CopyOutcome::Reader,
            CopyOutcome::Observed,
        ]
    );
    assert_eq!(model.processes.len(), 10);
}

/// With the VPI catalog or waveform support, every target stays.
#[test]
fn models_with_vpi_or_waves_keep_every_copy() {
    let mut signals = Signals::new();
    let w = signals.add("w", 8, false);
    let r = signals.add("r", 8, false);
    for waves in [false, true] {
        let processes = vec![
            signals.copy(w, signals.read(Q), &[Q], 0),
            signals.clocked("reader", vec![assign(r, signals.read(w), true)], 0),
        ];
        let mut model = signals.model(processes);
        model.vpi_catalog = !waves;
        model.waveform = waves;
        let before = model.processes.clone();
        let facts = facts(&model);
        let outcomes = forward_copies(&mut model, &facts);
        assert_eq!(outcomes, vec![CopyOutcome::ModelObserved]);
        assert_eq!(model.processes, before);
        assert!(model.signals.iter().all(|signal| !signal.omit));
    }
}

/// A chain of 100,000 copies collapses in one pass over the model: the reader at its end reads
/// the source.
#[test]
fn a_long_chain_collapses() {
    const COPIES: usize = 100_000;
    let mut signals = Signals::new();
    let first = signals.0.len();
    for index in 0..COPIES {
        signals.add(&format!("w{index}"), 8, false);
    }
    let r = signals.add("r", 8, false);
    let mut processes = (0..COPIES)
        .map(|index| {
            let source = if index == 0 { Q } else { first + index - 1 };
            signals.copy(first + index, signals.read(source), &[source], 0)
        })
        .collect::<Vec<_>>();
    processes.push(signals.clocked(
        "reader",
        vec![assign(r, signals.read(first + COPIES - 1), true)],
        0,
    ));
    let mut model = signals.model(processes);
    let facts = facts(&model);
    let outcomes = forward_copies(&mut model, &facts);
    assert!(outcomes
        .iter()
        .all(|outcome| *outcome == CopyOutcome::Forwarded));
    assert_eq!(model.processes.len(), 1);
    assert_eq!(reads_of(&mut model, "top.u0.reader"), vec![Q]);
}

/// The outcome of each copy of `source` (top `tb`), forwarded as a model without the VPI
/// catalog, by its process label, in process order.
fn outcomes_of(source: &str) -> Vec<(String, CopyOutcome)> {
    forwarded(source).1
}

/// The model of `source` (top `tb`) after forwarding without the VPI catalog, with
/// [`outcomes_of`].
fn forwarded(source: &str) -> (IrModel, Vec<(String, CopyOutcome)>) {
    let compiled = crate::core::compile::compile_sources_checked(
        &[crate::core::compile::OwnedSource::compilation_unit(
            "copies.sv",
            source,
        )],
        &crate::core::compile::CompileOpts {
            top: Some("tb".to_owned()),
            ..Default::default()
        },
    )
    .expect("the design compiles");
    let database = crate::core::db::Db::from_slang(&compiled.snapshot).expect("owned database");
    let lowered = super::super::lower_model(&database, &Default::default()).expect("lowers");
    let mut model = lowered.model;
    model.vpi_catalog = false;
    let labels = super::find_copies(&model)
        .iter()
        .map(|copy| model.processes[copy.process].label.clone())
        .collect::<Vec<_>>();
    let outcomes = forward_copies(&mut model, &lowered.copy_facts);
    let outcomes = labels.into_iter().zip(outcomes).collect();
    (model, outcomes)
}

/// A dependency on a bit range of a net-array cell names the cell inside its range: a reader
/// kept apart that waits on part of a forwarded cell waits on the cell's source instead, and a
/// procedure that waits on part of a cell in its body keeps the cell's copy.
#[test]
fn readers_of_a_part_of_a_cell_wait_on_the_source_or_keep_the_copy() {
    let (model, outcomes) = forwarded(
        "module m(input logic [3:0][7:0] w, input logic [3:0][7:0] v, output wire [15:0] slot,
                  output logic [7:0] seen);
           wire [3:0][7:0] na [0:1];
           assign na[1] = w;
           assign slot = na[1][3:2];
           assign na[0] = v;
           always @(na[0][1:0]) seen = seen + 8'd1;
         endmodule
         module tb;
           logic [3:0][7:0] w, v;
           wire [15:0] slot;
           wire [7:0] seen;
           m u(.w, .v, .slot, .seen);
           always @(slot) $display(\"%h\", slot);
         endmodule",
    );
    let outcomes = outcomes
        .into_iter()
        .map(|(_, outcome)| outcome)
        .collect::<Vec<_>>();
    assert_eq!(
        outcomes[..2],
        [CopyOutcome::Forwarded, CopyOutcome::OtherInstance],
        "{outcomes:?}"
    );
    assert_ne!(outcomes[2], CopyOutcome::Forwarded, "{outcomes:?}");
    let array = model
        .arrays
        .iter()
        .position(|array| array.net.is_some())
        .expect("the net array");
    let names_the_array = |dependency: &IrDependency| {
        let mut whole = dependency;
        while let IrDependency::PackedRange { storage, .. } = whole {
            whole = storage;
        }
        matches!(whole, IrDependency::ArrayElement { array: named, index: 1 } if *named == array)
    };
    for process in &model.processes {
        if let IrShape::SensLoop { reads } = &process.shape {
            assert!(!reads.iter().any(names_the_array), "{reads:?}");
        }
        if let Some(reads) = &process.member_reads {
            assert!(!reads.iter().any(names_the_array), "{reads:?}");
        }
    }
}

/// The cells of a net array that the design reads only at constant indices are forwarded, each
/// copy driving one; an array also read at an index known only at run time keeps its cells.
#[test]
fn constant_cells_of_a_net_array_are_forwarded() {
    let outcomes = outcomes_of(
        "module m(input logic clk, input logic [1:0] sel, output logic [7:0] o);
           wire [7:0] pw[4];
           wire [7:0] dw[4];
           for (genvar j = 0; j < 4; j++) begin : g
             logic [7:0] r;
             always_ff @(posedge clk) r <= r + 8'd1;
             assign pw[j] = r;
             assign dw[j] = r;
           end
           always_ff @(posedge clk) o <= pw[0] + pw[3] + dw[sel];
         endmodule
         module tb; logic clk; logic [1:0] sel; wire [7:0] o; m u(.clk, .sel, .o); endmodule",
    );
    let forwarded = outcomes
        .iter()
        .filter(|(_, outcome)| *outcome == CopyOutcome::Forwarded)
        .count();
    let kept = outcomes
        .iter()
        .filter(|(_, outcome)| *outcome == CopyOutcome::TargetStorage)
        .count();
    assert_eq!((forwarded, kept), (4, 4), "{outcomes:?}");
}

/// A hierarchical name, a sampled value function and a concurrent assertion keep the copies they
/// name; a plain read beside them does not.
#[test]
fn copies_named_by_a_hierarchical_name_a_sampled_value_or_an_assertion_are_kept() {
    let outcomes = outcomes_of(
        "module m(input logic clk);
           logic [7:0] q;
           wire [7:0] wh, ws, wa, wp;
           assign wh = q;
           assign ws = q;
           assign wa = q;
           assign wp = q;
           logic [7:0] a, b, c;
           always_ff @(posedge clk) begin
             q <= q + 8'd1;
             a <= m.wh;
             b <= $sampled(ws);
             c <= wp;
           end
           assert property (@(posedge clk) wa != 8'hff);
         endmodule
         module tb; logic clk; m u(.clk); endmodule",
    );
    let outcomes = outcomes
        .into_iter()
        .map(|(_, outcome)| outcome)
        .collect::<Vec<_>>();
    assert_eq!(
        outcomes,
        vec![
            CopyOutcome::Observed,
            CopyOutcome::Observed,
            CopyOutcome::Observed,
            CopyOutcome::Forwarded,
        ]
    );
}

/// A clocking block samples its signals: a copy it names keeps its target.
#[test]
fn a_copy_a_clocking_block_samples_is_kept() {
    let outcomes = outcomes_of(
        "module m(input logic clk);
           logic [7:0] q;
           wire [7:0] wc, wp;
           assign wc = q;
           assign wp = q;
           clocking cb @(posedge clk);
             input wc;
           endclocking
           logic [7:0] a, b;
           always_ff @(posedge clk) begin
             q <= q + 8'd1;
             a <= cb.wc;
             b <= wp;
           end
         endmodule
         module tb; logic clk; m u(.clk); endmodule",
    );
    let outcomes = outcomes
        .into_iter()
        .map(|(_, outcome)| outcome)
        .collect::<Vec<_>>();
    assert_eq!(
        outcomes,
        vec![CopyOutcome::Observed, CopyOutcome::Forwarded]
    );
}
