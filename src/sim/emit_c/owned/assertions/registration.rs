//! Registration precedes process startup and uses canonical alias dependencies.
//!
//! The model's constant registration data are tables of rows
//! (`rt/llg_rt.h`, registration tables) that one runtime call per category
//! registers, so `llg_model_assertions_init` stays a few lines however many
//! signals, clocks and assertions it registers.
use super::*;
use crate::sim::emit_c::model::vpi::pack::{escape_into, PIECE};
use std::collections::HashMap;

/// Rows per registration table. The unit split moves whole objects: tables
/// of at most this many rows spread a large model's registrations over its
/// units, and no object or function grows with the design. Smaller tables
/// only add table descriptors.
pub(in crate::sim::emit_c) const REGISTRATION_TABLE_ROWS: usize = 1024;

/// References per table, which bounds the function that stores them: a
/// table ends before a row that would pass it.
const REGISTRATION_TABLE_REFS: usize = 4096;

/// Pool bytes per table, below the 65,535 that 16-bit text fields address
/// and that MSVC takes in one concatenated string literal (C1091); each
/// piece stays below its 16,380 characters for one literal (C2026).
const REGISTRATION_POOL_BYTES: usize = 65_000;

pub(super) fn signal_name(model: &IrModel, index: usize) -> String {
    let signal = model.signal(index);
    if signal.net_alias.is_empty() {
        signal.c_name.clone()
    } else {
        format!("llg_net_alias_{index}.visible")
    }
}

/// A field of a registration row (`rt/llg_rt.h`, registration tables).
pub(super) enum Field {
    /// A constant C expression.
    Value(String),
    /// An object address, a reference of the table.
    Object(String),
    /// A function, a reference of the table.
    Function(String),
    /// A string of the table pool.
    Text(String),
    /// Consecutive object references: the field names the first.
    Objects(Vec<String>),
    /// The constant object `name` of type `ty` and `fields`, whose
    /// references index the same table: the field is a reference to it.
    Nested {
        ty: &'static str,
        name: String,
        fields: Fields,
    },
}

pub(super) type Fields = Vec<(&'static str, Field)>;

/// The references and pool bytes a row may add to its table.
fn bounds(fields: &Fields) -> (usize, usize) {
    fields
        .iter()
        .fold((0, 0), |(refs, bytes), (_, field)| match field {
            Field::Value(_) => (refs, bytes),
            Field::Object(_) | Field::Function(_) => (refs + 1, bytes),
            Field::Text(text) => (refs, bytes + text.len() + 1),
            Field::Objects(addresses) => (refs + addresses.len(), bytes),
            Field::Nested { fields, .. } => {
                let (nested_refs, nested_bytes) = bounds(fields);
                (refs + nested_refs + 1, bytes + nested_bytes)
            }
        })
}

/// The table being filled: its rows, the stores of its references, its
/// pool, and the nested objects its rows name.
#[derive(Default)]
struct Table {
    rows: String,
    count: usize,
    stores: Vec<String>,
    store_index: HashMap<String, usize>,
    pool: Vec<u8>,
    text_index: HashMap<String, usize>,
    nested: String,
}

/// A 16-bit field value: 0 for none, else index + 1. Only a single row with
/// more references or text than a table holds passes the range.
fn field_value(index: usize) -> Result<String, String> {
    let value = u16::try_from(index + 1)
        .map_err(|_| "registration row too large for one table".to_owned())?;
    Ok(format!("{value}u"))
}

impl Table {
    /// One reference per distinct store.
    fn reference(&mut self, store: String) -> Result<String, String> {
        let index = match self.store_index.get(&store) {
            Some(index) => *index,
            None => {
                let index = self.stores.len();
                self.store_index.insert(store.clone(), index);
                self.stores.push(store);
                index
            }
        };
        field_value(index)
    }

    /// One pool entry per distinct string.
    fn text(&mut self, text: &str) -> Result<String, String> {
        let offset = match self.text_index.get(text) {
            Some(offset) => *offset,
            None => {
                let offset = self.pool.len();
                self.pool.extend_from_slice(text.as_bytes());
                self.pool.push(0);
                self.text_index.insert(text.to_owned(), offset);
                offset
            }
        };
        field_value(offset)
    }

    /// Designated initializers of `fields`, their references and text
    /// added to the table.
    fn initializers(&mut self, fields: &Fields) -> Result<String, String> {
        let mut parts = Vec::with_capacity(fields.len());
        for (name, field) in fields {
            let value = match field {
                Field::Value(value) => value.clone(),
                Field::Object(address) => self.reference(format!("object = (void*){address}"))?,
                Field::Function(function) => {
                    self.reference(format!("function = (llg_reg_fn){function}"))?
                }
                Field::Text(text) => self.text(text)?,
                Field::Objects(addresses) if addresses.is_empty() => continue,
                Field::Objects(addresses) => {
                    let first = self.stores.len();
                    // Kept apart from `store_index`: a run is never shared.
                    self.stores.extend(
                        addresses
                            .iter()
                            .map(|address| format!("object = (void*){address}")),
                    );
                    field_value(first)?
                }
                Field::Nested { ty, name, fields } => {
                    // Its reference before those of its fields, which may
                    // be a long run.
                    let value = self.reference(format!("object = (void*)&{name}"))?;
                    let initializers = self.initializers(fields)?;
                    self.nested.push_str(&format!(
                        "static const {ty} {name} = {{ {initializers} }};\n\n"
                    ));
                    value
                }
            };
            parts.push(format!(".{name} = {value}"));
        }
        Ok(parts.join(", "))
    }
}

/// The rows of one registration call, in tables of at most
/// [`REGISTRATION_TABLE_ROWS`] rows, [`REGISTRATION_TABLE_REFS`] references
/// and [`REGISTRATION_POOL_BYTES`] pool bytes (a single larger row has a
/// table of its own), then the table descriptors the call takes. A table
/// is its rows, its pool and the function that stores its references, in
/// code: rows hold no address, so they need no load-time relocation. The
/// pools follow all rows, since registration reads the rows but not the
/// text, which is read only when it is reported; units keep the model's
/// data in source order, so the text does not share pages with the rows.
pub(super) struct Tables<'a> {
    out: &'a mut String,
    row_type: &'static str,
    prefix: &'static str,
    count: usize,
    written: usize,
    descriptors: Vec<String>,
    pools: String,
    table: Table,
}

impl<'a> Tables<'a> {
    pub(super) fn new(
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
            descriptors: Vec::new(),
            pools: String::new(),
            table: Table::default(),
        }
    }

    pub(super) fn row(&mut self, fields: Fields) -> Result<(), String> {
        let (refs, bytes) = bounds(&fields);
        let table = &self.table;
        if table.count == REGISTRATION_TABLE_ROWS
            || (table.count > 0
                && (table.stores.len() + refs > REGISTRATION_TABLE_REFS
                    || table.pool.len() + bytes > REGISTRATION_POOL_BYTES))
        {
            self.flush()?;
        }
        let initializers = self.table.initializers(&fields)?;
        self.table.rows.push_str("    { ");
        self.table.rows.push_str(&initializers);
        self.table.rows.push_str(" },\n");
        self.table.count += 1;
        self.written += 1;
        Ok(())
    }

    /// Write the filled table: its nested objects, reference stores and
    /// rows; keep its pool and descriptor for [`Tables::finish`].
    fn flush(&mut self) -> Result<(), String> {
        let table = std::mem::take(&mut self.table);
        let index = self.descriptors.len();
        let prefix = self.prefix;
        self.out.push_str(&table.nested);
        let pool = if table.pool.is_empty() {
            "NULL".to_owned()
        } else {
            // The literal's own NUL ends the last string.
            let name = format!("{prefix}_pool_{index}");
            self.pools.push_str(&format!(
                "static const llg_reg_pool_t {name}[{}] =\n",
                table.pool.len()
            ));
            let text = &table.pool[..table.pool.len() - 1];
            if text.is_empty() {
                self.pools.push_str("    \"\"");
            }
            for (at, piece) in text.chunks(PIECE).enumerate() {
                if at > 0 {
                    self.pools.push('\n');
                }
                self.pools.push_str("    \"");
                escape_into(piece, &mut self.pools);
                self.pools.push('"');
            }
            self.pools.push_str(";\n\n");
            name
        };
        let refs = if table.stores.is_empty() {
            "NULL".to_owned()
        } else {
            let name = format!("{prefix}_refs_{index}");
            self.out.push_str(&format!(
                "static LLG_COLD void {name}(volatile llg_reg_ref_t* refs) {{\n"
            ));
            for (at, store) in table.stores.iter().enumerate() {
                self.out.push_str(&format!("    refs[{at}].{store};\n"));
            }
            self.out.push_str("}\n\n");
            name
        };
        self.out.push_str(&format!(
            "static const {} {prefix}_rows_{index}[{}] = {{\n{}}};\n\n",
            self.row_type, table.count, table.rows
        ));
        let count = |value: usize, what: &str| {
            u32::try_from(value)
                .map_err(|_| format!("too many {what} in the {prefix} registration"))
        };
        self.descriptors.push(format!(
            "{{ .rows = {prefix}_rows_{index}, .pool = {pool}, .refs = {refs}, .count = {}u, \
             .pool_bytes = {}u, .ref_count = {}u }}",
            count(table.count, "rows")?,
            count(table.pool.len(), "pool bytes")?,
            count(table.stores.len(), "references")?,
        ));
        Ok(())
    }

    /// Close the tables: the name and count of their descriptors, or
    /// nothing for no rows.
    pub(super) fn finish(mut self) -> Result<Option<(String, usize)>, String> {
        if self.written != self.count {
            return Err(format!(
                "{} registration has {} rows of {}",
                self.prefix, self.written, self.count
            ));
        }
        if self.count == 0 {
            return Ok(None);
        }
        self.flush()?;
        self.out.push_str(&self.pools);
        let name = format!("{}_tables", self.prefix);
        self.out.push_str(&format!(
            "static const llg_reg_table_t {name}[{}] = {{\n",
            self.descriptors.len()
        ));
        for descriptor in &self.descriptors {
            self.out.push_str(&format!("    {descriptor},\n"));
        }
        self.out.push_str("};\n\n");
        Ok(Some((name, self.descriptors.len())))
    }

    /// Close the tables and return the line of `function` that registers
    /// them, or nothing for no rows.
    pub(super) fn finish_call(self, function: &str) -> Result<String, String> {
        Ok(match self.finish()? {
            Some((tables, count)) => {
                format!("    if (!{function}({tables}, {count}u)) return 0;\n")
            }
            None => String::new(),
        })
    }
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

/// Actions whose body many assertions share (`model/sharing.rs`): by
/// action process name, the `llg_assertion_action_class_t` of the body and
/// the action's member record in it.
#[derive(Default)]
pub(in crate::sim::emit_c) struct SharedActions {
    members: HashMap<String, (String, u32)>,
}

impl SharedActions {
    pub(in crate::sim::emit_c) fn insert(&mut self, action: String, class: String, member: u32) {
        self.members.insert(action, (class, member));
    }
}

pub(in crate::sim::emit_c) fn render(
    model: &IrModel,
    sampled_reads: &SampledReads,
    batches: &super::AssertionBatches,
    actions: &SharedActions,
) -> Result<String, String> {
    use Field::{Function, Object, Text, Value};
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
        let image = Object(format!(
            "&{}",
            crate::sim::emit_c::context::image_name(index)
        ));
        signals.row(if matches!(signal.ty, IrType::Real { .. }) {
            vec![
                ("real", Object(format!("&{}", signal.c_name))),
                ("real_image", image),
            ]
        } else {
            vec![
                ("value", Object(format!("&{}", signal_name(model, index)))),
                ("value_image", image),
            ]
        })?;
    }
    calls.push_str(&signals.finish_call("llg_sampled_register_signals")?);
    // Cell images precede the domains, whose initial values read them.
    let images = model.arrays.iter().filter(|array| array.sampled_image);
    let mut cells = Tables::new(
        &mut out,
        "llg_sampled_cells_row_t",
        "llg_reg_sampled_cells",
        images.clone().count(),
    );
    for array in images {
        let image = Object(format!("&{}", array.sampled_image_name()));
        let (cells_field, image_field) = if array.real {
            ("real_cells", "real_image")
        } else {
            ("cells", "image")
        };
        cells.row(vec![
            ("count", Value(format!("{}ULL", array.total))),
            (cells_field, Object(array.c_name.clone())),
            (image_field, image),
        ])?;
    }
    calls.push_str(&cells.finish_call("llg_sampled_register_cell_images")?);
    // Clocks precede the domains sampled on them; identities are IR indices.
    let mut clocks = Tables::new(
        &mut out,
        "llg_sampled_clock_row_t",
        "llg_reg_sampled_clock",
        model.sampled_clocks().len(),
    );
    for (index, clock) in model.sampled_clocks().iter().enumerate() {
        let mut fields = vec![("clock", Value(format!("{index}ULL")))];
        if let IrSampledClockKind::Edge { signal, posedge } = &clock.kind {
            fields.push((
                "signal",
                Object(format!("&{}", signal_name(model, *signal))),
            ));
            fields.push(("edge", Value(edge_name(*posedge).to_owned())));
        }
        if clock.gate.is_some() {
            fields.push(("gate", Function(sampled_clock_gate_name(index))));
        }
        clocks.row(fields)?;
    }
    calls.push_str(&clocks.finish_call("llg_sampled_register_clocks")?);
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
        domains.row(vec![
            ("identity", Value(format!("{index}ULL"))),
            ("clock", Value(format!("{}ULL", domain.clock))),
            (
                "history_ticks",
                Value(format!("{}ULL", domain.history_ticks)),
            ),
            ("value", Function(sampled_domain_callback_name(index))),
        ])?;
    }
    calls.push_str(&domains.finish_call("llg_sampled_register_domains")?);
    calls.push_str(&batches.domain_input_registrations(model, &mut out)?);
    // Batches precede their members, whose rows keep their place.
    calls.push_str(&batches.registrations(model, &mut out)?);
    calls.push_str(&assertion_tables(model, batches, actions, &mut out)?);
    // Inputs name their members by position, so they follow every assertion.
    calls.push_str(&batches.input_registrations(model, &mut out)?);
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
        let mut fields = vec![("solve", Function(set.solve().to_owned()))];
        if !set.assumes().is_empty() {
            fields.push(("assumes", Object(free_set_assumes_name(index))));
        }
        fields.push(("label", Text(set.label().to_owned())));
        fields.push(("count", Value(format!("{}u", set.assumes().len()))));
        sets.row(fields)?;
    }
    calls.push_str(&sets.finish_call("llg_checker_register_free_sets")?);
    // A run-time error a static initializer reported earlier is not a
    // registration failure: the run goes on as after the same error in a
    // process. Registration failures that only mark the run also end it.
    out.push_str(&format!(
        "static int32_t llg_model_assertions_init(void) {{\n    const int32_t llg_reported = llg_rt_failed();\n{calls}    return llg_reported || !llg_rt_failed();\n}}\n\n"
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
/// objects their rarer roles name.
fn assertion_tables(
    model: &IrModel,
    batches: &super::AssertionBatches,
    actions: &SharedActions,
    out: &mut String,
) -> Result<String, String> {
    let evaluated = || {
        model
            .assertions()
            .iter()
            .enumerate()
            .filter(|(index, _)| batches.evaluated(*index))
    };
    let mut extras = HashMap::new();
    // A batch member has none of the rarer roles (`IrAssertion::batchable`).
    for (index, assertion) in evaluated() {
        if batches.member(index).is_none() {
            if let Some(fields) = extra(model, index, assertion, out) {
                extras.insert(index, fields);
            }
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
            Some(batch) => batched(model, assertion, batch, actions),
            None => assertion_row(model, index, assertion, extras.remove(&index), actions)
                .map_err(|error| crate::sim::located::locate_at(assertion.location(), error))?,
        };
        rows.row(row)?;
    }
    rows.finish_call("llg_assertion_register_table")
}

/// The fields of an assertion's rarer roles (`llg_assertion_extra_t`), if
/// it has any; the edges of its endpoint's clocks go to `out`.
fn extra(
    model: &IrModel,
    index: usize,
    assertion: &IrAssertion,
    out: &mut String,
) -> Option<Fields> {
    use Field::{Function, Object, Objects, Value};
    let mut fields = Vec::new();
    let mut flags = Vec::new();
    if let Some(clock) = assertion.clock_gate() {
        fields.push(("clock_gate", Function(sampled_clock_gate_name(clock))));
    }
    if let Some(future) = assertion.future() {
        flags.push("LLG_ASSERTION_EXTRA_FUTURE");
        if future.slots() != 0 {
            fields.push((
                "future_capture",
                Function(super::assertion_capture_name(index)),
            ));
        }
        fields.push(("future_clock", Value(format!("{}ULL", future.clock()))));
        fields.push(("future_slots", Value(format!("{}u", future.slots()))));
    }
    if let Some(endpoint) = assertion.endpoint() {
        fields.push((
            "endpoint_event",
            Object(format!("&{}", model.event(endpoint.event()).c_name())),
        ));
        let clocks = endpoint.matched_clocks();
        if !clocks.is_empty() {
            let edges = format!("llg_assertion_{index}_edges");
            out.push_str(&format!(
                "static const int32_t {edges}[{}] = {{ {} }};\n",
                clocks.len(),
                clocks
                    .iter()
                    .map(|(_, posedge)| edge_name(*posedge))
                    .collect::<Vec<_>>()
                    .join(", "),
            ));
            fields.push((
                "endpoint_clocks",
                Objects(
                    clocks
                        .iter()
                        .map(|(signal, _)| format!("&{}", signal_name(model, *signal)))
                        .collect(),
                ),
            ));
            fields.push(("endpoint_edges", Object(edges)));
        }
        fields.push(("endpoint_index", Value(format!("{}u", endpoint.index()))));
        fields.push(("endpoint_slots", Value(format!("{}u", clocks.len()))));
    }
    if assertion.single_attempt() {
        flags.push("LLG_ASSERTION_EXTRA_SINGLE_ATTEMPT");
    }
    if let Some(procedural) = assertion.procedural() {
        flags.push("LLG_ASSERTION_EXTRA_PROCEDURAL");
        fields.push(("procedural_index", Value(format!("{procedural}u"))));
    }
    if fields.is_empty() && flags.is_empty() {
        return None;
    }
    if !flags.is_empty() {
        fields.push(("flags", Value(flags.join(" | "))));
    }
    Some(fields)
}

/// The fields every row ends with: actions and names. Returns the row
/// flags of the actions whose body is shared.
fn common_fields(
    assertion: &IrAssertion,
    actions: &SharedActions,
    fields: &mut Fields,
) -> [Option<&'static str>; 2] {
    let mut action =
        |name: Option<&str>, desc: &'static str, member: &'static str, flag: &'static str| {
            let name = name?;
            match actions.members.get(name) {
                Some((class, index)) => {
                    fields.push((desc, Field::Object(format!("&{class}"))));
                    fields.push((member, Field::Value(format!("{index}u"))));
                    Some(flag)
                }
                None => {
                    fields.push((desc, Field::Object(format!("&{name}_desc"))));
                    None
                }
            }
        };
    let pass = action(
        assertion.pass_action(),
        "pass_desc",
        "pass_member",
        "LLG_ASSERTION_ROW_PASS_SHARED",
    );
    let fail = action(
        assertion.fail_action(),
        "fail_desc",
        "fail_member",
        "LLG_ASSERTION_ROW_FAIL_SHARED",
    );
    fields.push(("label", Field::Text(assertion.label().to_owned())));
    fields.push(("location", Field::Text(assertion.location().to_owned())));
    fields.push(("scope", Field::Text(assertion.scope().to_owned())));
    [pass, fail]
}

fn disable_field(model: &IrModel, assertion: &IrAssertion, fields: &mut Fields) {
    if let Some(signal) = assertion.disable_signal() {
        fields.push((
            "disable",
            Field::Object(format!("&{}", signal_name(model, signal))),
        ));
    }
}

/// The row of an assertion no batch evaluates.
fn assertion_row(
    model: &IrModel,
    index: usize,
    assertion: &IrAssertion,
    extra: Option<Fields>,
    actions: &SharedActions,
) -> Result<Fields, String> {
    use Field::{Function, Object, Value};
    let mut fields = vec![(
        "clock",
        Object(format!("&{}", signal_name(model, assertion.clock_signal()))),
    )];
    disable_field(model, assertion, &mut fields);
    let abort = assertion.abort_condition().is_some();
    let form = if assertion.property().is_some() {
        fields.push((
            "consequent",
            Object(format!("&{}", super::property::program_name(index))),
        ));
        "LLG_ASSERTION_FORM_PROPERTY"
    } else if assertion.consequent_sequence().is_some() {
        if assertion.antecedent_sequence().is_some() {
            fields.push((
                "antecedent",
                Object(format!("&{}", assertion_sequence_name(index, "antecedent"))),
            ));
        }
        fields.push((
            "consequent",
            Object(format!("&{}", assertion_sequence_name(index, "consequent"))),
        ));
        "LLG_ASSERTION_FORM_SEQUENCE"
    } else {
        if assertion.consequent().is_none() {
            return Err(format!("assertion {index} has no consequent"));
        }
        if assertion.antecedent().is_some() {
            fields.push((
                "antecedent",
                Function(assertion_predicate_name(index, "antecedent")),
            ));
        }
        fields.push((
            "consequent",
            Function(assertion_predicate_name(index, "consequent")),
        ));
        "LLG_ASSERTION_FORM_PREDICATE"
    };
    let property = form == "LLG_ASSERTION_FORM_PROPERTY";
    if abort && !property {
        fields.push((
            "abort_condition",
            Function(assertion_predicate_name(index, "abort")),
        ));
    }
    let [pass_shared, fail_shared] = common_fields(assertion, actions, &mut fields);
    if let Some(extra) = extra {
        fields.push((
            "extra",
            Field::Nested {
                ty: "llg_assertion_extra_t",
                name: assertion_extra_name(index),
                fields: extra,
            },
        ));
    }
    fields.push(("identity", Value(format!("{}ULL", assertion.identity()))));
    fields.push(("form", Value(form.to_owned())));
    fields.push(("kind", Value(kind_name(assertion).to_owned())));
    fields.push(("edge", Value(edge_name(assertion.posedge()).to_owned())));
    // A property program has its own operators; the others take `|->` and
    // the kind and domain of an accept_on/reject_on.
    let operators = !property;
    if operators || pass_shared.is_some() || fail_shared.is_some() {
        fields.push((
            "flags",
            Value(flags([
                (operators && assertion.overlapped()).then_some("LLG_ASSERTION_ROW_OVERLAPPED"),
                (operators && abort && assertion.abort_reject())
                    .then_some("LLG_ASSERTION_ROW_ABORT_REJECT"),
                (operators && abort && assertion.abort_sync())
                    .then_some("LLG_ASSERTION_ROW_ABORT_SYNC"),
                pass_shared,
                fail_shared,
            ])),
        ));
    }
    Ok(fields)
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
fn batched(
    model: &IrModel,
    assertion: &IrAssertion,
    batch: u32,
    actions: &SharedActions,
) -> Fields {
    use Field::Value;
    let mut fields = Vec::new();
    disable_field(model, assertion, &mut fields);
    let [pass_shared, fail_shared] = common_fields(assertion, actions, &mut fields);
    fields.push(("identity", Value(format!("{}ULL", assertion.identity()))));
    fields.push(("batch", Value(format!("{batch}u"))));
    fields.push(("form", Value("LLG_ASSERTION_FORM_BATCHED".to_owned())));
    fields.push(("kind", Value(kind_name(assertion).to_owned())));
    fields.push((
        "flags",
        Value(flags([
            assertion
                .overlapped()
                .then_some("LLG_ASSERTION_ROW_OVERLAPPED"),
            assertion
                .antecedent()
                .map(|_| "LLG_ASSERTION_ROW_ANTECEDENT"),
            pass_shared,
            fail_shared,
        ])),
    ));
    fields
}
