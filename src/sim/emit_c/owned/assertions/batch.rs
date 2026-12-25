//! Compiled per-clock evaluation of predicate assertions: the batches of
//! `llg_assertion_register_batches` (`rt/llg_rt.h`), their chunk functions
//! and their registration rows.
use super::*;
use crate::sim::emit_c::context::SampledInputs;

/// Members per chunk function. A chunk function evaluates this many
/// assertions of one leading clock edge in line. Fewer members make more
/// calls and prologues per edge; more make the C compiler's whole-program
/// optimization slower than the predicate functions they replace
/// (`docs/sim_performance_tradeoffs.md`, predicate assertions evaluated per
/// clock edge).
pub(in crate::sim::emit_c) const ASSERTION_BATCH_CHUNK: usize = 8;

/// The batches of a model: the registered assertions that
/// [`IrAssertion::batchable`](crate::sim::ir::IrAssertion::batchable)
/// admits, grouped by leading clock edge in registration order, unless the
/// model keeps assertion coverage tables (whose items count and call back
/// every attempt) or a free checker variable set names the assume.
pub(in crate::sim::emit_c) struct AssertionBatches {
    /// Whether each assertion is registered, by IR index.
    evaluated: Vec<bool>,
    /// The batch of each assertion, by IR index.
    member_of: Vec<Option<u32>>,
    batches: Vec<Batch>,
    /// The inputs of every member that may settle, by position, collected
    /// while the chunk functions render ([`AssertionBatches::chunks`]).
    inputs: std::cell::RefCell<Vec<(u32, SampledInputs)>>,
    /// The inputs of every followed history domain, by domain index,
    /// collected while the domain callbacks render
    /// ([`AssertionBatches::follow_domains`]).
    domain_inputs: std::cell::RefCell<Vec<(usize, SampledInputs)>>,
}

struct Batch {
    clock: usize,
    posedge: bool,
    /// The members' IR indices and their positions in registration order.
    members: Vec<(usize, u32)>,
}

impl AssertionBatches {
    pub(in crate::sim::emit_c) fn plan(model: &IrModel) -> Result<Self, String> {
        let free_assumes = model.free_set_assumes();
        let evaluated = model.evaluated_assertions();
        let mut keys = std::collections::HashMap::new();
        let mut batches: Vec<Batch> = Vec::new();
        let mut member_of = Vec::with_capacity(model.assertions().len());
        let mut position = 0u32;
        for (index, assertion) in model.assertions().iter().enumerate() {
            if !evaluated[index] {
                member_of.push(None);
                continue;
            }
            let batched = model.assertion_coverage.is_none()
                && assertion.batchable()
                && !(assertion.kind() == IrConcurrentAssertionKind::Assume
                    && free_assumes.contains(&assertion.identity()));
            if batched {
                let key = (assertion.clock_signal(), assertion.posedge());
                let batch = *keys.entry(key).or_insert_with(|| {
                    batches.push(Batch {
                        clock: key.0,
                        posedge: key.1,
                        members: Vec::new(),
                    });
                    batches.len() - 1
                });
                let member = &mut batches[batch].members;
                u32::try_from(member.len())
                    .map_err(|_| "too many assertions in one batch".to_owned())?;
                member_of.push(Some(
                    u32::try_from(batch).map_err(|_| "too many assertion batches".to_owned())?,
                ));
                member.push((index, position));
            } else {
                member_of.push(None);
            }
            position = position
                .checked_add(1)
                .ok_or_else(|| "too many concurrent assertions".to_owned())?;
        }
        Ok(Self {
            evaluated,
            member_of,
            batches,
            inputs: std::cell::RefCell::new(Vec::new()),
            domain_inputs: std::cell::RefCell::new(Vec::new()),
        })
    }

    /// Whether assertion `index` is registered
    /// ([`IrModel::evaluated_assertions`]).
    pub(in crate::sim::emit_c) fn evaluated(&self, index: usize) -> bool {
        self.evaluated[index]
    }

    /// The batch of assertion `index`, if a batch evaluates it.
    pub(in crate::sim::emit_c) fn member(&self, index: usize) -> Option<u32> {
        self.member_of[index]
    }

    /// Record the history domains whose samples the runtime follows, with
    /// what each reads.
    pub(in crate::sim::emit_c) fn follow_domains(&self, domains: Vec<(usize, SampledInputs)>) {
        *self.domain_inputs.borrow_mut() = domains;
    }

    /// The input rows of the followed history domains, written to `out`,
    /// and their registration line, which follows the domains'.
    pub(in crate::sim::emit_c) fn domain_input_registrations(
        &self,
        model: &IrModel,
        out: &mut String,
    ) -> Result<String, String> {
        use super::registration::{Field, Tables};
        let domains = self.domain_inputs.borrow();
        let count = domains
            .iter()
            .map(|(_, inputs)| inputs.signals.len() + inputs.arrays.len())
            .sum();
        let mut rows = Tables::new(
            out,
            "llg_sampled_domain_input_row_t",
            "llg_reg_domain_input",
            count,
        );
        for (domain, inputs) in domains.iter() {
            let domain = || ("domain", Field::Value(format!("{domain}ULL")));
            for &signal in &inputs.signals {
                rows.row(vec![
                    domain(),
                    (
                        "signal",
                        Field::Object(format!(
                            "&{}",
                            super::registration::signal_name(model, signal)
                        )),
                    ),
                ])?;
            }
            for &array in &inputs.arrays {
                rows.row(vec![
                    domain(),
                    ("cells", Field::Object(model.array(array).c_name.clone())),
                ])?;
            }
        }
        rows.finish_call("llg_sampled_register_domain_inputs")
    }

    /// The chunk functions of every batch.
    pub(in crate::sim::emit_c) fn chunks(&self, base: &RCtx<'_>) -> Result<String, String> {
        let mut out = String::new();
        let mut inputs = Vec::new();
        for (batch_index, batch) in self.batches.iter().enumerate() {
            for (chunk_index, members) in batch.members.chunks(ASSERTION_BATCH_CHUNK).enumerate() {
                out.push_str(&chunk(
                    base,
                    batch,
                    batch_index,
                    chunk_index,
                    members,
                    &mut inputs,
                )?);
            }
        }
        *self.inputs.borrow_mut() = inputs;
        Ok(out)
    }

    /// The chunk tables and rows of every batch, written to `out`, and the
    /// registration line, which precedes every assertion's: the runtime
    /// takes each member's position from its row's place.
    pub(in crate::sim::emit_c) fn registrations(
        &self,
        model: &IrModel,
        out: &mut String,
    ) -> Result<String, String> {
        use super::registration::{Field, Tables};
        let chunk_counts = self
            .batches
            .iter()
            .map(|batch| batch.members.len().div_ceil(ASSERTION_BATCH_CHUNK))
            .collect::<Vec<_>>();
        let mut rows = Tables::new(
            out,
            "llg_assertion_batch_row_t",
            "llg_reg_assertion_batch",
            self.batches.len(),
        );
        for (batch, chunks) in self.batches.iter().zip(&chunk_counts) {
            rows.row(vec![
                (
                    "clock",
                    Field::Object(format!(
                        "&{}",
                        super::registration::signal_name(model, batch.clock)
                    )),
                ),
                ("members", Field::Value(format!("{}u", batch.members.len()))),
                ("chunk_count", Field::Value(format!("{chunks}u"))),
                (
                    "chunk_members",
                    Field::Value(format!("{ASSERTION_BATCH_CHUNK}u")),
                ),
                (
                    "edge",
                    Field::Value(
                        if batch.posedge {
                            "LLG_EV_POSEDGE"
                        } else {
                            "LLG_EV_NEGEDGE"
                        }
                        .to_owned(),
                    ),
                ),
            ])?;
        }
        let Some((batches, batch_tables)) = rows.finish()? else {
            return Ok(String::new());
        };
        let mut chunks = Tables::new(
            out,
            "llg_assertion_chunk_row_t",
            "llg_reg_assertion_chunk",
            chunk_counts.iter().sum(),
        );
        for (batch_index, count) in chunk_counts.iter().enumerate() {
            for chunk_index in 0..*count {
                chunks.row(vec![(
                    "chunk",
                    Field::Function(chunk_name(batch_index, chunk_index)),
                )])?;
            }
        }
        let (chunks, chunk_tables) = chunks
            .finish()?
            .ok_or_else(|| "assertion batches without chunks".to_owned())?;
        Ok(format!(
            "    if (!llg_assertion_register_batches({batches}, {batch_tables}u, {chunks}, {chunk_tables}u)) return 0;\n"
        ))
    }

    /// The input rows of the members that may settle, written to `out`, and
    /// their registration line, which follows every assertion's: a row names
    /// its member by position.
    pub(in crate::sim::emit_c) fn input_registrations(
        &self,
        model: &IrModel,
        out: &mut String,
    ) -> Result<String, String> {
        use super::registration::{Field, Tables};
        let inputs = self.inputs.borrow();
        let count = inputs
            .iter()
            .map(|(_, inputs)| inputs.signals.len() + inputs.arrays.len() + inputs.domains.len())
            .sum();
        let mut rows = Tables::new(
            out,
            "llg_assertion_input_row_t",
            "llg_reg_assertion_input",
            count,
        );
        for (position, inputs) in inputs.iter() {
            let position = || ("position", Field::Value(format!("{position}u")));
            for &signal in &inputs.signals {
                rows.row(vec![
                    position(),
                    (
                        "signal",
                        Field::Object(format!(
                            "&{}",
                            super::registration::signal_name(model, signal)
                        )),
                    ),
                ])?;
            }
            for &array in &inputs.arrays {
                rows.row(vec![
                    position(),
                    ("cells", Field::Object(model.array(array).c_name.clone())),
                ])?;
            }
            for (&domain, &window) in &inputs.domains {
                rows.row(vec![
                    position(),
                    ("domain", Field::Value(format!("{}ULL", domain + 1))),
                    ("window", Field::Value(format!("{window}u"))),
                ])?;
            }
        }
        rows.finish_call("llg_assertion_register_inputs")
    }
}

fn chunk_name(batch: usize, chunk: usize) -> String {
    format!("llg_assertion_batch_{batch}_{chunk}")
}

/// What a member's in-line evaluation shows when its state is exactly
/// `LLG_ASSERTION_BATCH_EDGE`: a false antecedent is a vacuous success that
/// the chunk only counts; a consequent that fails goes on in the predicate
/// engine and one that holds is a quiet pass (no pass action); a `|=>`
/// attempt with a true antecedent lives on. A member with attempts in
/// progress hands over both predicates. `st` and `llg_vacuous` are the
/// chunk function's.
///
/// A quiet outcome whose predicates read only inputs the runtime follows
/// (`tracked`) settles the member: its state byte keeps the outcome until
/// one of those inputs changes, and edges before that repeat it without an
/// evaluation. No attempt while `disable iff` holds settles as well; the
/// condition's own watch ends that. Returns the inputs of the outcomes that
/// settle, or `None` when none does on its inputs.
fn member(
    frame: &mut Frame<'_, '_>,
    owner: &Batch,
    assertion: &IrAssertion,
    position: u32,
    disabled: &str,
) -> Result<Option<SampledInputs>, String> {
    const EDGE: &str = "LLG_ASSERTION_BATCH_EDGE";
    let engine = format!("llg_assertion_batch_values({position}u, ");
    let settle = |vacuous: bool| {
        format!(
            "st[{position}] = (uint8_t)({EDGE} | LLG_ASSERTION_BATCH_SETTLED{});",
            if vacuous {
                " | LLG_ASSERTION_BATCH_SETTLED_VACUOUS"
            } else {
                ""
            }
        )
    };
    frame.line("{");
    frame.line(format!("const uint8_t b = st[{position}];"));
    frame.line("const uint8_t s = (uint8_t)(b & ~LLG_ASSERTION_BATCH_SETTLED_BITS);");
    frame.line(format!(
        "if (s == {EDGE} && (b & LLG_ASSERTION_BATCH_SETTLED)) {{"
    ));
    frame.line("llg_vacuous += (b & LLG_ASSERTION_BATCH_SETTLED_VACUOUS) != 0;");
    frame.line(format!(
        "}} else if (s == {EDGE} ? !{disabled} : (s & ({EDGE} | LLG_ASSERTION_BATCH_ATTEMPTS)) == ({EDGE} | LLG_ASSERTION_BATCH_ATTEMPTS)) {{"
    ));
    let mut settled: Option<SampledInputs> = None;
    let antecedent = match assertion.antecedent() {
        Some(expression) => {
            let (truth, read) = predicate(frame, owner, expression)?;
            frame.line(format!("if (!{truth} && s == {EDGE}) {{"));
            frame.line("llg_vacuous++;");
            if let Some(read) = &read {
                frame.line(settle(true));
                settled = Some(read.clone());
            }
            frame.line("} else {");
            Some((truth, read))
        }
        None => None,
    };
    let antecedent_bits = antecedent
        .as_ref()
        .map(|(truth, _)| {
            format!(
                "({truth} ? LLG_ASSERTION_BATCH_ANTECEDENT : 0u) | LLG_ASSERTION_BATCH_ANTECEDENT_READ | "
            )
        })
        .unwrap_or_default();
    let consequent = assertion
        .consequent()
        .ok_or_else(|| "batched assertion has no consequent".to_owned())?;
    if !assertion.overlapped() {
        frame.line(format!("if (s == {EDGE}) {{"));
        frame.line(format!("{engine}{antecedent_bits}0u);"));
        frame.line("} else {");
    }
    let (truth, read) = predicate(frame, owner, consequent)?;
    let values = format!(
        "{engine}{antecedent_bits}({truth} ? LLG_ASSERTION_BATCH_CONSEQUENT : 0u) | LLG_ASSERTION_BATCH_CONSEQUENT_READ);"
    );
    if assertion.overlapped() {
        frame.line(format!("if (s != {EDGE} || !{truth}) {values}"));
        // A quiet pass repeats while neither predicate's inputs change.
        let pass = match (&antecedent, read) {
            (None, Some(read)) => Some(read),
            (Some((_, Some(first))), Some(read)) => Some(first.clone().union(read)),
            _ => None,
        };
        if let Some(pass) = pass {
            frame.line(format!("else {}", settle(false)));
            settled = Some(match settled {
                Some(vacuous) => vacuous.union(pass),
                None => pass,
            });
        }
    } else {
        frame.line(values);
        frame.line("}");
    }
    if antecedent.is_some() {
        frame.line("}");
    }
    if disabled != "0" {
        frame.line(format!("}} else if (s == {EDGE}) {{"));
        frame.line(settle(false));
    }
    frame.line("}");
    frame.line("}");
    Ok(settled)
}

/// The truth value of one predicate, and what it reads when the runtime
/// follows all of it.
fn predicate(
    frame: &mut Frame<'_, '_>,
    owner: &Batch,
    expression: &IrExpr,
) -> Result<(String, Option<SampledInputs>), String> {
    let reads = frame.ctx.sampled_reads;
    reads.begin_inputs();
    let truth = frame.condition(expression);
    let read = reads.take_inputs();
    let truth = truth?;
    let tracked = tracked(frame.ctx.model, owner, &read);
    Ok((truth, tracked.then_some(read)))
}

/// Whether the runtime sees every change of what `inputs` reads: sampled
/// images, and history domains of the batch's own clock edge with no gate,
/// which tick at each of its edges before the batch runs. A domain read in
/// a step without its tick would see the step's own values.
fn tracked(model: &IrModel, owner: &Batch, inputs: &SampledInputs) -> bool {
    !inputs.opaque
        && inputs.domains.keys().all(|&domain| {
            let clock = &model.sampled_clocks()[model.sampled_domains()[domain].clock];
            clock.gate.is_none()
                && matches!(
                    clock.kind,
                    IrSampledClockKind::Edge { signal, posedge }
                        if signal == owner.clock && posedge == owner.posedge
                )
        })
}

/// One chunk function: the members' disable iff conditions are read once,
/// as their current values (16.13: not sampled), which nothing changes
/// while the chunk runs.
fn chunk(
    base: &RCtx<'_>,
    owner: &Batch,
    batch: usize,
    chunk: usize,
    members: &[(usize, u32)],
    inputs: &mut Vec<(u32, SampledInputs)>,
) -> Result<String, String> {
    let model = base.model;
    let ctx = RCtx {
        sampled: true,
        activation_label: None,
        ..*base
    };
    let mut frame = Frame::new(&ctx);
    frame.assertion_calls = true;
    frame.line("int32_t depth = 0; (void)depth;");
    frame.line("uint64_t llg_vacuous = 0;");
    let mut disables = std::collections::BTreeMap::new();
    for (index, _) in members {
        if let Some(signal) = model.assertions()[*index].disable_signal() {
            let next = disables.len();
            disables.entry(signal).or_insert(next);
        }
    }
    for (signal, slot) in &disables {
        frame.line(format!(
            "const int32_t llg_disabled_{slot} = sv4_to_bool({});",
            super::registration::signal_name(model, *signal)
        ));
    }
    for (index, position) in members {
        let assertion = &model.assertions()[*index];
        let disabled = assertion
            .disable_signal()
            .map(|signal| format!("llg_disabled_{}", disables[&signal]))
            .unwrap_or_else(|| "0".to_owned());
        let settled = member(&mut frame, owner, assertion, *position, &disabled)
            .map_err(|error| crate::sim::located::locate_at(assertion.location(), error))?;
        if let Some(read) = settled {
            inputs.push((*position, read));
        }
    }
    frame.end_frame_scopes();
    frame.line("return llg_vacuous;");
    Ok(format!(
        "static uint64_t {}(uint8_t* st) {{\n{}\n}}\n\n",
        chunk_name(batch, chunk),
        frame.callback_code("return llg_vacuous;")
    ))
}
