//! Registration precedes process startup and uses canonical alias dependencies.
//!
//! The model's constant registration data are tables of rows
//! (`rt/llg_rt.h`, registration tables) that one runtime call per category
//! registers, so `llg_model_assertions_init` stays a few lines however many
//! signals, clocks and assertions it registers.
use super::*;

/// Rows per registration table. The unit split moves whole objects: tables
/// of this many rows spread a large model's registrations over its units,
/// and no object or function grows with the design. Smaller tables only
/// add table pointers.
pub(in crate::sim::emit_c) const REGISTRATION_TABLE_ROWS: usize = 1024;

pub(super) fn signal_name(model: &IrModel, index: usize) -> String {
    let signal = model.signal(index);
    if signal.net_alias.is_empty() {
        signal.c_name.clone()
    } else {
        format!("llg_net_alias_{index}.visible")
    }
}

/// The rows of one registration call, written in place into `static const`
/// tables of [`REGISTRATION_TABLE_ROWS`] rows, then the table of tables the
/// call takes.
struct Tables<'a> {
    out: &'a mut String,
    row_type: &'static str,
    prefix: &'static str,
    count: usize,
    written: usize,
}

impl<'a> Tables<'a> {
    fn new(
        out: &'a mut String,
        row_type: &'static str,
        prefix: &'static str,
        count: usize,
    ) -> Self {
        Self {
            out,
            row_type,
            prefix,
            count,
            written: 0,
        }
    }

    /// One row of designated initializers.
    fn row(&mut self, fields: &str) {
        if self.written.is_multiple_of(REGISTRATION_TABLE_ROWS) {
            if self.written > 0 {
                self.out.push_str("};\n\n");
            }
            let length = (self.count - self.written).min(REGISTRATION_TABLE_ROWS);
            self.out.push_str(&format!(
                "static const {} {}_rows_{}[{length}] = {{\n",
                self.row_type,
                self.prefix,
                self.written / REGISTRATION_TABLE_ROWS
            ));
        }
        self.out.push_str("    { ");
        self.out.push_str(fields);
        self.out.push_str(" },\n");
        self.written += 1;
    }

    /// Close the tables and return the line of `function` that registers
    /// them, or nothing for no rows.
    fn finish(self, function: &str) -> Result<String, String> {
        if self.written != self.count {
            return Err(format!(
                "{} registration has {} rows of {}",
                self.prefix, self.written, self.count
            ));
        }
        if self.count == 0 {
            return Ok(String::new());
        }
        let count = u32::try_from(self.count)
            .map_err(|_| format!("too many rows in the {} registration", self.prefix))?;
        self.out.push_str("};\n\n");
        let tables = (0..self.count.div_ceil(REGISTRATION_TABLE_ROWS))
            .map(|table| format!("{}_rows_{table}", self.prefix))
            .collect::<Vec<_>>();
        self.out.push_str(&format!(
            "static const {}* const {}_tables[{}] = {{ {} }};\n\n",
            self.row_type,
            self.prefix,
            tables.len(),
            tables.join(", ")
        ));
        Ok(format!(
            "    if (!{function}({}_tables, {REGISTRATION_TABLE_ROWS}u, {count}u)) return 0;\n",
            self.prefix
        ))
    }
}

/// The registration of `rows` (designated initializers) collected first.
pub(super) fn table(
    out: &mut String,
    row_type: &'static str,
    prefix: &'static str,
    rows: &[String],
    function: &str,
) -> Result<String, String> {
    let mut tables = Tables::new(out, row_type, prefix, rows.len());
    for row in rows {
        tables.row(row);
    }
    tables.finish(function)
}

fn edge_name(posedge: bool) -> &'static str {
    if posedge {
        "LLG_EV_POSEDGE"
    } else {
        "LLG_EV_NEGEDGE"
    }
}

/// `" | "`-joined flag names, or `0`.
fn flags(names: impl IntoIterator<Item = Option<&'static str>>) -> String {
    let names = names.into_iter().flatten().collect::<Vec<_>>();
    if names.is_empty() {
        "0".to_owned()
    } else {
        names.join(" | ")
    }
}

pub(in crate::sim::emit_c) fn render(
    model: &IrModel,
    sampled_reads: &SampledReads,
    batches: &super::AssertionBatches,
) -> Result<String, String> {
    let mut out = String::new();
    let mut calls = String::new();
    // The Preponed snapshot holds exactly the signals rendered code reads
    // through it (`SampledReads`); every time step copies each of them.
    // Values only: per-slot history belongs to clocking skews, which
    // register their sources separately; keeping it here would grow with
    // simulated time.
    // Each registration sets the pointer through which reads find the image.
    let mut signals = Tables::new(
        &mut out,
        "llg_sampled_signal_row_t",
        "llg_reg_sampled_signal",
        sampled_reads.signals().len(),
    );
    for index in sampled_reads.signals() {
        let signal = model.signal(index);
        let image = crate::sim::emit_c::context::image_name(index);
        if matches!(signal.ty, IrType::Real { .. }) {
            signals.row(&format!(
                ".real = &{}, .real_image = &{image}",
                signal.c_name
            ));
        } else {
            signals.row(&format!(
                ".value = &{}, .value_image = &{image}",
                signal_name(model, index)
            ));
        }
    }
    calls.push_str(&signals.finish("llg_sampled_register_signals")?);
    // Cell images precede the domains, whose initial values read them.
    let images = model.arrays.iter().filter(|array| array.sampled_image);
    let mut cells = Tables::new(
        &mut out,
        "llg_sampled_cells_row_t",
        "llg_reg_sampled_cells",
        images.clone().count(),
    );
    for array in images {
        if array.real {
            cells.row(&format!(
                ".real_cells = {}, .real_image = &{}, .count = {}ULL",
                array.c_name,
                array.sampled_image_name(),
                array.total
            ));
        } else {
            cells.row(&format!(
                ".cells = {}, .image = &{}, .count = {}ULL",
                array.c_name,
                array.sampled_image_name(),
                array.total
            ));
        }
    }
    calls.push_str(&cells.finish("llg_sampled_register_cell_images")?);
    // Clocks precede the domains sampled on them; identities are IR indices.
    let mut clocks = Tables::new(
        &mut out,
        "llg_sampled_clock_row_t",
        "llg_reg_sampled_clock",
        model.sampled_clocks().len(),
    );
    for (index, clock) in model.sampled_clocks().iter().enumerate() {
        let gate = clock
            .gate
            .as_ref()
            .map(|_| format!(", .gate = {}", sampled_clock_gate_name(index)))
            .unwrap_or_default();
        match &clock.kind {
            IrSampledClockKind::Edge { signal, posedge } => clocks.row(&format!(
                ".clock = {index}ULL, .signal = &{}{gate}, .edge = {}",
                signal_name(model, *signal),
                edge_name(*posedge)
            )),
            IrSampledClockKind::Event => clocks.row(&format!(".clock = {index}ULL{gate}")),
        }
    }
    calls.push_str(&clocks.finish("llg_sampled_register_clocks")?);
    let histories = model
        .sampled_domains()
        .iter()
        .enumerate()
        .filter(|(_, domain)| domain.history_ticks != 0);
    let mut domains = Tables::new(
        &mut out,
        "llg_sampled_domain_row_t",
        "llg_reg_sampled_domain",
        histories.clone().count(),
    );
    for (index, domain) in histories {
        domains.row(&format!(
            ".identity = {index}ULL, .clock = {}ULL, .value = {}, .history_ticks = {}ULL",
            domain.clock,
            sampled_domain_callback_name(index),
            domain.history_ticks,
        ));
    }
    calls.push_str(&domains.finish("llg_sampled_register_domains")?);
    // Batches precede their members, whose rows keep their place.
    calls.push_str(&batches.registrations(model, &mut out)?);
    calls.push_str(&assertion_tables(model, batches, &mut out)?);
    // Free checker variable sets name assumes registered above.
    for (index, set) in model.free_sets().iter().enumerate() {
        if !set.assumes().is_empty() {
            out.push_str(&format!(
                "static const uint64_t {}[{}] = {{ {} }};\n",
                free_set_assumes_name(index),
                set.assumes().len(),
                set.assumes()
                    .iter()
                    .map(|identity| format!("{identity}ULL"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    let mut sets = Tables::new(
        &mut out,
        "llg_free_set_row_t",
        "llg_reg_free_set",
        model.free_sets().len(),
    );
    for (index, set) in model.free_sets().iter().enumerate() {
        let assumes = if set.assumes().is_empty() {
            String::new()
        } else {
            format!(", .assumes = {}", free_set_assumes_name(index))
        };
        sets.row(&format!(
            ".solve = {}{assumes}, .label = {}, .count = {}u",
            set.solve(),
            c_string_literal(set.label()),
            set.assumes().len(),
        ));
    }
    calls.push_str(&sets.finish("llg_checker_register_free_sets")?);
    // A run-time error a static initializer reported earlier is not a
    // registration failure: the run goes on as after the same error in a
    // process. Registration failures that only mark the run also end it.
    out.push_str(&format!(
        "static int llg_model_assertions_init(void) {{\n    const int llg_reported = llg_rt_failed();\n{calls}    return llg_reported || !llg_rt_failed();\n}}\n\n"
    ));
    Ok(out)
}

fn free_set_assumes_name(index: usize) -> String {
    format!("llg_reg_free_set_{index}_assumes")
}

fn assertion_extra_name(index: usize) -> String {
    format!("llg_assertion_{index}_extra")
}

/// The rows of every registered assertion in registration order, after the
/// objects of their rarer roles.
fn assertion_tables(
    model: &IrModel,
    batches: &super::AssertionBatches,
    out: &mut String,
) -> Result<String, String> {
    let evaluated = || {
        model
            .assertions()
            .iter()
            .enumerate()
            .filter(|(index, _)| model.assertion_evaluated(*index))
    };
    let mut extras = std::collections::HashSet::new();
    // A batch member has none of the rarer roles (`IrAssertion::batchable`).
    for (index, assertion) in evaluated() {
        if batches.member(index).is_none() && extra(model, index, assertion, out) {
            extras.insert(index);
        }
    }
    let mut rows = Tables::new(
        out,
        "llg_assertion_row_t",
        "llg_reg_assertion",
        evaluated().count(),
    );
    for (index, assertion) in evaluated() {
        let row = match batches.member(index) {
            Some(batch) => batched(model, assertion, batch),
            None => assertion_row(model, index, assertion, extras.contains(&index))
                .map_err(|error| crate::sim::located::locate_at(assertion.location(), error))?,
        };
        rows.row(&row);
    }
    rows.finish("llg_assertion_register_table")
}

/// The object of an assertion's rarer roles (`llg_assertion_extra_t`) and
/// the clocks of its endpoint, if it has any of them.
fn extra(model: &IrModel, index: usize, assertion: &IrAssertion, out: &mut String) -> bool {
    let mut fields = Vec::new();
    let mut flags = Vec::new();
    if let Some(clock) = assertion.clock_gate() {
        fields.push(format!(".clock_gate = {}", sampled_clock_gate_name(clock)));
    }
    if let Some(future) = assertion.future() {
        flags.push("LLG_ASSERTION_EXTRA_FUTURE");
        if future.slots() != 0 {
            fields.push(format!(
                ".future_capture = {}",
                super::assertion_capture_name(index)
            ));
        }
        fields.push(format!(".future_clock = {}ULL", future.clock()));
        fields.push(format!(".future_slots = {}u", future.slots()));
    }
    if let Some(endpoint) = assertion.endpoint() {
        fields.push(format!(
            ".endpoint_event = &{}",
            model.event(endpoint.event()).c_name()
        ));
        let clocks = endpoint.matched_clocks();
        if !clocks.is_empty() {
            out.push_str(&format!(
                "static sv4_t* const llg_assertion_{index}_clocks[{}] = {{ {} }};\n\
                 static const int32_t llg_assertion_{index}_edges[{}] = {{ {} }};\n",
                clocks.len(),
                clocks
                    .iter()
                    .map(|(signal, _)| format!("&{}", signal_name(model, *signal)))
                    .collect::<Vec<_>>()
                    .join(", "),
                clocks.len(),
                clocks
                    .iter()
                    .map(|(_, posedge)| edge_name(*posedge))
                    .collect::<Vec<_>>()
                    .join(", "),
            ));
            fields.push(format!(".endpoint_clocks = llg_assertion_{index}_clocks"));
            fields.push(format!(".endpoint_edges = llg_assertion_{index}_edges"));
        }
        fields.push(format!(".endpoint_index = {}u", endpoint.index()));
        fields.push(format!(".endpoint_slots = {}u", clocks.len()));
    }
    if assertion.single_attempt() {
        flags.push("LLG_ASSERTION_EXTRA_SINGLE_ATTEMPT");
    }
    if let Some(procedural) = assertion.procedural() {
        flags.push("LLG_ASSERTION_EXTRA_PROCEDURAL");
        fields.push(format!(".procedural_index = {procedural}u"));
    }
    if fields.is_empty() && flags.is_empty() {
        return false;
    }
    if !flags.is_empty() {
        fields.push(format!(".flags = {}", flags.join(" | ")));
    }
    out.push_str(&format!(
        "static const llg_assertion_extra_t {} = {{ {} }};\n\n",
        assertion_extra_name(index),
        fields.join(", ")
    ));
    true
}

/// The fields every row ends with: actions, names and identity.
fn common_fields(assertion: &IrAssertion, fields: &mut Vec<String>) {
    if let Some(action) = assertion.pass_action() {
        fields.push(format!(".pass_desc = &{action}_desc"));
    }
    if let Some(action) = assertion.fail_action() {
        fields.push(format!(".fail_desc = &{action}_desc"));
    }
    fields.push(format!(".label = {}", c_string_literal(assertion.label())));
    fields.push(format!(
        ".location = {}",
        c_string_literal(assertion.location())
    ));
    fields.push(format!(".scope = {}", c_string_literal(assertion.scope())));
}

fn disable_field(model: &IrModel, assertion: &IrAssertion, fields: &mut Vec<String>) {
    if let Some(signal) = assertion.disable_signal() {
        fields.push(format!(".disable = &{}", signal_name(model, signal)));
    }
}

/// The row of an assertion no batch evaluates.
fn assertion_row(
    model: &IrModel,
    index: usize,
    assertion: &IrAssertion,
    has_extra: bool,
) -> Result<String, String> {
    let mut fields = vec![format!(
        ".clock = &{}",
        signal_name(model, assertion.clock_signal())
    )];
    disable_field(model, assertion, &mut fields);
    let abort = assertion.abort_condition().is_some();
    let form = if assertion.property().is_some() {
        "LLG_ASSERTION_FORM_PROPERTY"
    } else if assertion.consequent_sequence().is_some() {
        if assertion.antecedent_sequence().is_some() {
            fields.push(format!(
                ".antecedent_sequence = &{}",
                assertion_sequence_name(index, "antecedent")
            ));
        }
        fields.push(format!(
            ".consequent_sequence = &{}",
            assertion_sequence_name(index, "consequent")
        ));
        "LLG_ASSERTION_FORM_SEQUENCE"
    } else {
        if assertion.consequent().is_none() {
            return Err(format!("assertion {index} has no consequent"));
        }
        if assertion.antecedent().is_some() {
            fields.push(format!(
                ".antecedent = {}",
                assertion_predicate_name(index, "antecedent")
            ));
        }
        fields.push(format!(
            ".consequent = {}",
            assertion_predicate_name(index, "consequent")
        ));
        "LLG_ASSERTION_FORM_PREDICATE"
    };
    let property = form == "LLG_ASSERTION_FORM_PROPERTY";
    if property {
        fields.push(format!(
            ".program = &{}",
            super::property::program_name(index)
        ));
    } else if abort {
        fields.push(format!(
            ".abort_condition = {}",
            assertion_predicate_name(index, "abort")
        ));
    }
    common_fields(assertion, &mut fields);
    if has_extra {
        fields.push(format!(".extra = &{}", assertion_extra_name(index)));
    }
    fields.push(format!(".identity = {}ULL", assertion.identity()));
    fields.push(format!(".form = {form}"));
    fields.push(format!(".kind = {}", kind_name(assertion)));
    fields.push(format!(".edge = {}", edge_name(assertion.posedge())));
    // A property program has its own operators; the others take `|->` and
    // the kind and domain of an accept_on/reject_on.
    if !property {
        fields.push(format!(
            ".flags = {}",
            flags([
                assertion
                    .overlapped()
                    .then_some("LLG_ASSERTION_ROW_OVERLAPPED"),
                (abort && assertion.abort_reject()).then_some("LLG_ASSERTION_ROW_ABORT_REJECT"),
                (abort && assertion.abort_sync()).then_some("LLG_ASSERTION_ROW_ABORT_SYNC"),
            ])
        ));
    }
    Ok(fields.join(", "))
}

fn kind_name(assertion: &IrAssertion) -> &'static str {
    match assertion.kind() {
        IrConcurrentAssertionKind::Assert => "LLG_ASSERTION_ASSERT",
        IrConcurrentAssertionKind::Assume => "LLG_ASSERTION_ASSUME",
        IrConcurrentAssertionKind::Cover => "LLG_ASSERTION_COVER",
        // A predicate-registered sequence has at most one match per
        // attempt, so only the sequence engine needs the match count.
        IrConcurrentAssertionKind::CoverSequence if assertion.consequent_sequence().is_some() => {
            "LLG_ASSERTION_COVER_SEQUENCE"
        }
        IrConcurrentAssertionKind::CoverSequence => "LLG_ASSERTION_COVER",
        IrConcurrentAssertionKind::Expect => "LLG_ASSERTION_EXPECT",
    }
}

/// The row of a batch member: its clock is its batch's.
fn batched(model: &IrModel, assertion: &IrAssertion, batch: u32) -> String {
    let mut fields = Vec::new();
    disable_field(model, assertion, &mut fields);
    common_fields(assertion, &mut fields);
    fields.push(format!(".identity = {}ULL", assertion.identity()));
    fields.push(format!(".batch = {batch}u"));
    fields.push(".form = LLG_ASSERTION_FORM_BATCHED".to_owned());
    fields.push(format!(".kind = {}", kind_name(assertion)));
    fields.push(format!(
        ".flags = {}",
        flags([
            assertion
                .overlapped()
                .then_some("LLG_ASSERTION_ROW_OVERLAPPED"),
            assertion
                .antecedent()
                .map(|_| "LLG_ASSERTION_ROW_ANTECEDENT"),
        ])
    ));
    fields.join(", ")
}
