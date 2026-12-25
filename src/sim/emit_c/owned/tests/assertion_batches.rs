//! Predicate assertions that a compiled per-clock batch evaluates
//! (`AssertionBatches`): grouped by leading clock edge in registration
//! order, chunked, registered at their place; every other assertion keeps
//! its predicate functions and plain registration.
use super::*;
use crate::sim::emit_c::model::render_with_sharing_threshold;
use crate::sim::emit_c::owned::assertions::{ASSERTION_BATCH_CHUNK, REGISTRATION_TABLE_ROWS};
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
    ExecutionModel::lower(ir_model(members, coverage)).unwrap()
}

fn ir_model(members: usize, coverage: bool) -> IrModel {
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
    model
}

/// The identities of the plain and of the batched registrations, in order,
/// and each batched one's batch and position (its row).
fn registrations(source: &str) -> (Vec<u64>, Vec<(u64, u32, usize)>) {
    let mut plain = Vec::new();
    let mut batched = Vec::new();
    for (position, row) in registration_rows(source, "llg_reg_assertion")
        .into_iter()
        .enumerate()
    {
        let identity = row_field(&row, "identity")
            .unwrap()
            .trim_end_matches("ULL")
            .parse()
            .unwrap();
        if row_field(&row, "form") == Some("LLG_ASSERTION_FORM_BATCHED") {
            let batch = row_field(&row, "batch").unwrap();
            batched.push((
                identity,
                batch.trim_end_matches('u').parse().unwrap(),
                position,
            ));
        } else {
            assert_eq!(
                row_field(&row, "form"),
                Some("LLG_ASSERTION_FORM_PREDICATE")
            );
            plain.push(identity);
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
    // Members take the positions of their rows, which the chunk functions
    // read; the assume on the other clock edge (identity 5) is batch 1.
    let positions = (0..members + 3)
        .filter(|&position| ![1, 3, 5].contains(&position))
        .collect::<Vec<_>>();
    for (identity, batch, position) in &batched {
        assert_eq!(*batch, u32::from(*identity == 5), "{identity}");
        assert_eq!(*batch == 0, positions.contains(position), "{identity}");
        assert!(
            source.contains(&format!("const uint8_t b = st[{position}];")),
            "{source}"
        );
    }
    assert_eq!(
        registration_rows(&source, "llg_reg_assertion_batch"),
        vec![
            format!(
                ".clock = &G_clk, .members = {members}u, .chunk_count = 2u, \
                 .chunk_members = {ASSERTION_BATCH_CHUNK}u, .edge = LLG_EV_POSEDGE"
            ),
            format!(
                ".clock = &G_clk2, .members = 1u, .chunk_count = 1u, \
                 .chunk_members = {ASSERTION_BATCH_CHUNK}u, .edge = LLG_EV_NEGEDGE"
            ),
        ],
        "{source}"
    );
    // Batches register before every assertion.
    assert!(
        source.find("llg_assertion_register_batches(").unwrap()
            < source.find("llg_assertion_register_table(").unwrap(),
        "{source}"
    );
    // The chunk rows list every batch's chunk functions in batch order.
    assert_eq!(
        registration_rows(&source, "llg_reg_assertion_chunk"),
        [
            ".chunk = llg_assertion_batch_0_0",
            ".chunk = llg_assertion_batch_0_1",
            ".chunk = llg_assertion_batch_1_0",
        ],
        "{source}"
    );
    // Batched predicates live in the chunk functions only.
    assert!(!source.contains("llg_assertion_0_consequent"), "{source}");
    assert!(source.contains("llg_assertion_1_consequent"), "{source}");
    assert!(source.contains("llg_assertion_3_consequent"), "{source}");
    assert!(source.contains("static uint64_t llg_assertion_batch_0_1(uint8_t* st)"));
    // A `|=>` member with a true antecedent hands it over without reading
    // its consequent; the disable condition is read once per chunk.
    assert!(
        source.contains("llg_assertion_batch_values(2u, (_llg_pi32_"),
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

/// A quiet outcome settles a member on the sampled images its predicates
/// read: a vacuous success on the antecedent's, a quiet `|->` pass on both
/// predicates', no attempt under `disable iff` on nothing (its condition's
/// watch ends it). One input row per member and input, after every
/// assertion.
#[test]
fn quiet_members_settle_on_the_inputs_they_read() {
    let members = ASSERTION_BATCH_CHUNK + 3;
    let source = render_with_sharing_threshold(&model(members, false), 4).unwrap();
    let (_, batched) = registrations(&source);
    let mut expected = Vec::new();
    for (index, (identity, _, position)) in batched.iter().enumerate() {
        // Identity 5 is the assume of Shape::new() on the other clock.
        let member = index - usize::from(index > 3);
        let (antecedent, overlapped, disable) = if *identity == 5 {
            (true, true, true)
        } else {
            (member % 3 != 0, member % 4 != 1, member % 2 == 0)
        };
        let settle = |vacuous: bool| {
            format!(
                "st[{position}] = (uint8_t)(LLG_ASSERTION_BATCH_EDGE | LLG_ASSERTION_BATCH_SETTLED{});",
                if vacuous { " | LLG_ASSERTION_BATCH_SETTLED_VACUOUS" } else { "" }
            )
        };
        assert_eq!(
            source.contains(&settle(true)),
            antecedent,
            "{identity}: {source}"
        );
        let pass = format!("else {}", settle(false));
        assert_eq!(source.contains(&pass), overlapped, "{identity}: {source}");
        let disabled = format!(
            "}} else if (s == LLG_ASSERTION_BATCH_EDGE) {{\n    {}",
            settle(false)
        );
        assert_eq!(source.contains(&disabled), disable, "{identity}: {source}");
        let row = |signal: &str| format!(".position = {position}u, .signal = &{signal}");
        if antecedent {
            expected.push((*identity == 5, row("G_a")));
        }
        if overlapped {
            expected.push((*identity == 5, row("G_b")));
        }
    }
    // The batches' chunks render in batch order, and so do their rows.
    expected.sort_by_key(|(other, _)| *other);
    let expected: Vec<_> = expected.into_iter().map(|(_, row)| row).collect();
    assert_eq!(
        registration_rows(&source, "llg_reg_assertion_input"),
        expected
    );
    assert!(
        source.find("llg_assertion_register_table(").unwrap()
            < source.find("llg_assertion_register_inputs(").unwrap(),
        "{source}"
    );
}

/// A history domain is an input only on the member's own clock edge, where
/// it ticks at each edge before the batch runs: a `$past` of another clock
/// reads a sample its edges do not follow, so that predicate never settles.
#[test]
fn history_domains_of_other_clocks_keep_their_members_evaluated() {
    let mut model = ir_model(0, false);
    for signal in [CLOCK, OTHER_CLOCK] {
        model.sampled_clocks.push(IrSampledClock::new(
            IrSampledClockKind::Edge {
                signal,
                posedge: true,
            },
            None,
        ));
    }
    for clock in [0, 1] {
        model
            .sampled_domains
            .push(IrSampledDomain::new(clock, read(A), 1));
    }
    for domain in [0, 1] {
        model.assertions.push(assertion(
            domain as u64,
            Shape {
                disable: false,
                consequent: super::sampled_reads::sampled(
                    IrSampledFunc::Past,
                    read(A),
                    Some(domain),
                ),
                ..Shape::new()
            },
        ));
    }
    let source = render_with_sharing_threshold(&ExecutionModel::lower(model).unwrap(), 4).unwrap();
    let pass = |position: u32| {
        format!("else st[{position}] = (uint8_t)(LLG_ASSERTION_BATCH_EDGE | LLG_ASSERTION_BATCH_SETTLED);")
    };
    assert!(source.contains(&pass(0)), "{source}");
    assert!(!source.contains(&pass(1)), "{source}");
    assert_eq!(
        registration_rows(&source, "llg_reg_assertion_input"),
        [
            ".position = 0u, .signal = &G_a",
            ".position = 0u, .domain = 1ULL, .window = 2u",
            ".position = 1u, .signal = &G_a",
        ],
        "{source}"
    );
}

/// A history domain whose sample is pure and reads only sampled images is
/// followed: one row per domain and image, after the domains. A sample with
/// a query of scheduler state, or one that reads another domain's history,
/// is evaluated at every tick.
#[test]
fn pure_history_domains_follow_the_images_they_read() {
    let mut model = ir_model(0, false);
    model.sampled_clocks.push(IrSampledClock::new(
        IrSampledClockKind::Edge {
            signal: CLOCK,
            posedge: true,
        },
        None,
    ));
    let query = IrExpr::new(
        IrExprKind::RuntimeQuery(IrRuntimeQuery::InitialTimeStep),
        1,
        false,
        None,
    );
    let both = IrExpr::new(
        IrExprKind::Bin {
            op: IrBinOp::BitAnd,
            a: Box::new(read(A)),
            b: Box::new(read(B)),
        },
        1,
        false,
        None,
    );
    let samples = [
        read(A),
        both,
        query,
        super::sampled_reads::sampled(IrSampledFunc::Past, read(B), Some(0)),
    ];
    for sample in samples {
        model
            .sampled_domains
            .push(IrSampledDomain::new(0, sample, 1));
    }
    for domain in 0..4 {
        model.assertions.push(assertion(
            domain as u64,
            Shape {
                disable: false,
                antecedent: false,
                consequent: super::sampled_reads::sampled(
                    IrSampledFunc::Past,
                    read(A),
                    Some(domain),
                ),
                ..Shape::new()
            },
        ));
    }
    let source = render_with_sharing_threshold(&ExecutionModel::lower(model).unwrap(), 4).unwrap();
    assert_eq!(
        registration_rows(&source, "llg_reg_domain_input"),
        [
            ".domain = 0ULL, .signal = &G_a",
            ".domain = 1ULL, .signal = &G_a",
            ".domain = 1ULL, .signal = &G_b",
        ],
        "{source}"
    );
    assert!(
        source.find("llg_sampled_register_domains(").unwrap()
            < source.find("llg_sampled_register_domain_inputs(").unwrap(),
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

/// Registration rows hold no address, so no row needs a load-time
/// relocation: every field of every row is an integer or an `LLG_` constant,
/// and the addresses are stores, one at a time through a volatile pointer,
/// in each table's reference function.
#[test]
fn registration_rows_hold_no_address() {
    let source =
        render_with_sharing_threshold(&model(ASSERTION_BATCH_CHUNK + 3, false), 4).unwrap();
    let constant = |value: &str| {
        value
            .trim_end_matches("ULL")
            .trim_end_matches('u')
            .parse::<u64>()
            .is_ok()
            || value.split(" | ").all(|name| {
                name.starts_with("LLG_")
                    && name
                        .bytes()
                        .all(|byte| byte.is_ascii_uppercase() || byte == b'_')
            })
    };
    let mut rows = 0;
    let mut inside = false;
    for line in source.lines() {
        if line.starts_with("static const llg_") && line.contains("_rows_") && line.ends_with("= {")
        {
            inside = true;
        } else if inside && line == "};" {
            inside = false;
        } else if inside {
            rows += 1;
            let fields = line.trim().trim_start_matches("{ ").trim_end_matches(" },");
            for field in fields.split(", ") {
                let (_, value) = field.split_once(" = ").expect(field);
                assert!(constant(value), "{line}");
            }
        }
    }
    // The sampled signals, batches, chunks and assertions of the model.
    assert!(rows > ASSERTION_BATCH_CHUNK + 6, "{source}");
    let functions = source
        .matches("_refs_0(volatile llg_reg_ref_t* refs) {")
        .count();
    assert!(functions >= 3, "{source}");
    assert_eq!(
        source.matches("_refs_0(llg_reg_ref_t*").count(),
        0,
        "{source}"
    );
}

/// Registration reads the rows of a call, not their text, which is read only
/// when it is reported: the pools of every table follow all rows of the
/// call, so units, which keep the model's data in source order, do not put
/// the text on the pages registration reads.
#[test]
fn registration_text_follows_every_row() {
    let source =
        render_with_sharing_threshold(&model(REGISTRATION_TABLE_ROWS + 8, false), 4).unwrap();
    let at = |name: &str| {
        source
            .find(&format!(" {name}["))
            .unwrap_or_else(|| panic!("{name}"))
    };
    let order = [
        at("llg_reg_assertion_rows_0"),
        at("llg_reg_assertion_rows_1"),
        at("llg_reg_assertion_pool_0"),
        at("llg_reg_assertion_pool_1"),
        at("llg_reg_assertion_tables"),
    ];
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{order:?}");
}

/// The fail actions of assertions that differ only in their instance share
/// one body (`model/sharing.rs`): each registration row names the class of
/// that body and its own member record, so no action keeps a descriptor or
/// a reference of its own. Without sharing every row names its action's
/// descriptor.
#[test]
fn assertion_actions_share_one_body_per_shape() {
    let mut model = ir_model(ASSERTION_BATCH_CHUNK + 3, false);
    // The fail actions of one source line.
    for process in &mut model.processes {
        if process.label().ends_with(".fail") {
            process.origin = crate::sim::semantic::Origin::Source {
                path: "t.sv".into(),
                line: 7,
                column: 3,
                end_line: 7,
                end_column: 9,
                logical: None,
            };
        }
    }
    let execution = ExecutionModel::lower(model).unwrap();
    let shared = render_with_sharing_threshold(&execution, 4).unwrap();
    let rows = registration_rows(&shared, "llg_reg_assertion");
    assert_eq!(rows.len(), execution.ir().assertions().len());
    let mut classes = std::collections::BTreeMap::<&str, Vec<u32>>::new();
    for row in &rows {
        let class = row_field(row, "fail_desc").unwrap();
        assert!(class.starts_with("&llg_action_class_"), "{row}");
        assert!(
            row_field(row, "flags")
                .unwrap()
                .contains("LLG_ASSERTION_ROW_FAIL_SHARED"),
            "{row}"
        );
        let member = row_field(row, "fail_member").unwrap();
        classes
            .entry(class)
            .or_default()
            .push(member.trim_end_matches('u').parse().unwrap());
    }
    for (class, members) in &classes {
        let mut sorted = members.clone();
        sorted.sort_unstable();
        assert_eq!(
            sorted,
            (0..members.len() as u32).collect::<Vec<_>>(),
            "{class}"
        );
        let object = format!(
            "static const llg_assertion_action_class_t {} = {{",
            class.trim_start_matches('&')
        );
        assert!(shared.contains(&object), "{shared}");
    }
    assert!(!shared.contains("p_fail_0_desc"), "{shared}");
    let unshared = render_with_sharing_threshold(&execution, usize::MAX).unwrap();
    for (row, assertion) in registration_rows(&unshared, "llg_reg_assertion")
        .iter()
        .zip(execution.ir().assertions())
    {
        let action = format!("&{}_desc", assertion.fail_action().unwrap());
        assert_eq!(row_field(row, "fail_desc"), Some(action.as_str()), "{row}");
        assert_eq!(row_field(row, "fail_member"), None, "{row}");
    }
    assert!(!unshared.contains("llg_assertion_action_class_t llg_"));
}
