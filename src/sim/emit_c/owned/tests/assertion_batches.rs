//! Predicate assertions that a compiled per-clock batch evaluates
//! (`AssertionBatches`): grouped by leading clock edge in registration
//! order, chunked, registered at their place; every other assertion keeps
//! its predicate functions and plain registration.
use super::*;
use crate::sim::emit_c::model::render_with_sharing_threshold;
use crate::sim::emit_c::owned::assertions::ASSERTION_BATCH_CHUNK;
use crate::sim::ir::{IrAssertionCoverage, IrRuntimeQuery};

const CLOCK: usize = 0;
const OTHER_CLOCK: usize = 1;
const A: usize = 2;
const B: usize = 3;
const DISABLE: usize = 4;

fn read(signal: usize) -> IrExpr {
    IrExpr::new(IrExprKind::SigRead(signal), 1, false, None)
}

struct Shape {
    clock: usize,
    posedge: bool,
    antecedent: bool,
    overlapped: bool,
    disable: bool,
    pass: bool,
    kind: IrConcurrentAssertionKind,
    consequent: IrExpr,
}

impl Shape {
    fn new() -> Self {
        Self {
            clock: CLOCK,
            posedge: true,
            antecedent: true,
            overlapped: true,
            disable: true,
            pass: false,
            kind: IrConcurrentAssertionKind::Assert,
            consequent: read(B),
        }
    }
}

fn assertion(identity: u64, shape: Shape) -> IrAssertion {
    IrAssertion::new(
        identity,
        "tb".to_owned(),
        format!("a{identity}"),
        "tb:1".to_owned(),
        shape.kind,
        shape.clock,
        shape.posedge,
        shape.disable.then_some(DISABLE),
        shape.antecedent.then(|| read(A)),
        shape.consequent,
        shape.overlapped,
        shape.pass.then(|| format!("p_pass_{identity}")),
        Some(format!("p_fail_{identity}")),
    )
}

/// Assertions 0..members on the posedge of CLOCK, interleaved with
/// assertions the predicate engine keeps and with a batch on the negedge of
/// OTHER_CLOCK.
fn model(members: usize, coverage: bool) -> ExecutionModel {
    let mut model = IrModel::new("assertion_batches".to_owned(), 1).unwrap();
    for name in ["G_clk", "G_clk2", "G_a", "G_b", "G_dis"] {
        model.signals.push(
            IrSignal::new(
                name.to_owned(),
                None,
                IrType::Packed {
                    width: 1,
                    signed: false,
                    two_state: false,
                },
                None,
            )
            .unwrap(),
        );
    }
    let mut identity = 0u64;
    let mut push = |model: &mut IrModel, shape: Shape| {
        model.assertions.push(assertion(identity, shape));
        identity += 1;
    };
    for member in 0..members {
        push(
            &mut model,
            Shape {
                antecedent: member % 3 != 0,
                overlapped: member % 4 != 1,
                disable: member % 2 == 0,
                ..Shape::new()
            },
        );
        match member {
            // A pass action, and a predicate that reads scheduler state.
            0 => push(
                &mut model,
                Shape {
                    pass: true,
                    ..Shape::new()
                },
            ),
            1 => push(
                &mut model,
                Shape {
                    consequent: IrExpr::new(
                        IrExprKind::RuntimeQuery(IrRuntimeQuery::InitialTimeStep),
                        1,
                        false,
                        None,
                    ),
                    ..Shape::new()
                },
            ),
            2 => push(
                &mut model,
                Shape {
                    clock: OTHER_CLOCK,
                    posedge: false,
                    kind: IrConcurrentAssertionKind::Assume,
                    ..Shape::new()
                },
            ),
            _ => {}
        }
    }
    for identity in 0..identity {
        for arm in ["pass", "fail"] {
            model.processes.push(IrProcess::new(
                format!("p_{arm}_{identity}"),
                format!("tb.assertion[{identity}].{arm}"),
                IrShape::RunOnce,
                Vec::new(),
                Vec::new(),
            ));
        }
    }
    if coverage {
        model.assertion_coverage = Some(IrAssertionCoverage::default());
    }
    ExecutionModel::lower(model).unwrap()
}

/// The identities of the plain and of the batched registrations, in order,
/// and each batched one's batch and member.
fn registrations(source: &str) -> (Vec<u64>, Vec<(u64, u32, u32)>) {
    let mut plain = Vec::new();
    let mut batched = Vec::new();
    for line in source.lines() {
        if line.contains("llg_assertion_register(") {
            let identity = line.split(", ").nth(10).unwrap();
            plain.push(identity.trim_end_matches("ULL").parse().unwrap());
        } else if let Some(args) = line.split("llg_assertion_register_batched(").nth(1) {
            let args = args.split(", ").collect::<Vec<_>>();
            batched.push((
                args[7].trim_end_matches("ULL").parse().unwrap(),
                args[0].trim_end_matches('u').parse().unwrap(),
                args[1].trim_end_matches('u').parse().unwrap(),
            ));
        }
    }
    (plain, batched)
}

#[test]
fn predicate_assertions_are_batched_by_leading_clock_edge() {
    let members = ASSERTION_BATCH_CHUNK + 3;
    let source = render_with_sharing_threshold(&model(members, false), 4).unwrap();
    let (plain, batched) = registrations(&source);
    // The pass action (identity 1) and the runtime query (3) stay plain.
    assert_eq!(plain, vec![1, 3], "{source}");
    assert_eq!(batched.len(), members + 1, "{source}");
    // Members are numbered in registration order within their batch; the
    // assume on the other clock edge (identity 5) is batch 1.
    let mut next = [0u32; 2];
    for (identity, batch, member) in &batched {
        assert_eq!(*batch, u32::from(*identity == 5), "{identity}");
        assert_eq!(*member, next[*batch as usize]);
        next[*batch as usize] += 1;
    }
    // Batches register before every assertion, each member at its
    // registration position.
    let first = source.find("llg_assertion_register").unwrap();
    assert!(
        source
            .find("if (!llg_assertion_batch(0u, &G_clk, LLG_EV_POSEDGE")
            .unwrap()
            < first
    );
    assert!(
        source
            .find("if (!llg_assertion_batch(1u, &G_clk2, LLG_EV_NEGEDGE")
            .unwrap()
            < first
    );
    let positions = (0..members + 3)
        .filter(|&position| ![1, 3, 5].contains(&position))
        .map(|position| format!("{position}u"))
        .collect::<Vec<_>>()
        .join(", ");
    assert!(
        source.contains(&format!(
            "llg_assertion_batch_0_at[{members}] = {{ {positions} }};"
        )),
        "{source}"
    );
    assert!(
        source.contains(
            "llg_assertion_batch_0_fns[2] = { llg_assertion_batch_0_0, llg_assertion_batch_0_1 };"
        ),
        "{source}"
    );
    assert!(
        source.contains("llg_assertion_batch_1_at[1] = { 5u };"),
        "{source}"
    );
    // Batched predicates live in the chunk functions only.
    assert!(!source.contains("llg_assertion_0_consequent"), "{source}");
    assert!(source.contains("llg_assertion_1_consequent"), "{source}");
    assert!(source.contains("llg_assertion_3_consequent"), "{source}");
    assert!(source.contains("static uint64_t llg_assertion_batch_0_1(const uint8_t* st)"));
    // A `|=>` member with a true antecedent hands it over without reading
    // its consequent; the disable condition is read once per chunk.
    assert!(
        source.contains("llg_assertion_batch_values(2u, (_llg_scalar_"),
        "{source}"
    );
    assert_eq!(
        source
            .matches("const int32_t llg_disabled_0 = sv4_to_bool(G_dis);")
            .count(),
        3,
        "{source}"
    );
}

#[test]
fn coverage_tables_keep_every_assertion_in_the_predicate_engine() {
    let source = render_with_sharing_threshold(&model(4, true), 4).unwrap();
    let (plain, batched) = registrations(&source);
    assert_eq!(plain, (0..7).collect::<Vec<_>>(), "{source}");
    assert!(batched.is_empty(), "{source}");
    assert!(!source.contains("llg_assertion_batch"), "{source}");
}
