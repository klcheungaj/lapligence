//! Functional coverage (IEEE 1800-2009 19): static coverpoint tables and
//! the statements and queries that drive `coverage/coverage.c`.
use super::native::NativeKind;
use super::*;
use crate::sim::emit_c::model::vpi::pack::{render_rows, Pack};
use crate::sim::ir::{
    IrCoverAutomatic, IrCoverBinShape, IrCoverBound, IrCoverCount, IrCoverCross,
    IrCoverTransitions, IrCoverageApiCall, IrCoverageQuery, IrCoverageScope, IrCoverageStmt,
    IrCoverageTextQuery, IrFsmExpression, IrPlusArgTarget, IrStatementItem,
};

fn group_name(group: usize) -> String {
    format!("llg_cov_group_{group}")
}

fn type_name(coverage_type: usize) -> String {
    format!("llg_cov_type_{coverage_type}")
}

fn bound(bound: IrCoverBound) -> (&'static str, u64) {
    match bound {
        IrCoverBound::Key(key) => ("LLG_COV_BOUND_KEY", key),
        IrCoverBound::Slot(slot) => ("LLG_COV_BOUND_SLOT", u64::from(slot)),
        IrCoverBound::Min => ("LLG_COV_BOUND_MIN", 0),
        IrCoverBound::Max => ("LLG_COV_BOUND_MAX", 0),
    }
}

fn optional_string(value: Option<&str>) -> String {
    value.map_or_else(|| "NULL".to_owned(), c_string_literal)
}

/// A comment option: `NULL` stands for the default "".
fn comment(value: &str) -> String {
    optional_string(Some(value).filter(|value| !value.is_empty()))
}

/// A static array named `name`, or `NULL` when it has no rows.
fn static_array(out: &mut String, element: &str, name: &str, rows: Vec<String>) -> String {
    if rows.is_empty() {
        return "NULL".to_owned();
    }
    out.push_str(&format!(
        "static const {element} {name}[] = {{\n    {}\n}};\n",
        rows.join(",\n    ")
    ));
    name.to_owned()
}

fn item_rows(items: &[crate::sim::ir::IrCoverItem]) -> Vec<String> {
    items
        .iter()
        .map(|item| {
            let (lo_kind, lo) = bound(item.lo);
            let (hi_kind, hi) = bound(item.hi);
            format!(
                "{{ UINT64_C({lo}), UINT64_C({hi}), {lo_kind}, {hi_kind}, {} }}",
                optional_string(item.site.as_deref())
            )
        })
        .collect()
}

/// The tables of one cross; returns the row of the group's cross array.
fn cross_tables(out: &mut String, prefix: &str, cross: &IrCoverCross) -> String {
    let dims = static_array(
        out,
        "uint32_t",
        &format!("{prefix}_dims"),
        cross
            .points
            .iter()
            .map(|point| format!("{point}u"))
            .collect(),
    );
    let items = static_array(
        out,
        "llg_cov_item_t",
        &format!("{prefix}_items"),
        item_rows(&cross.items),
    );
    let selects = static_array(
        out,
        "llg_cov_select_t",
        &format!("{prefix}_selects"),
        cross
            .selects
            .iter()
            .map(|select| {
                format!(
                    "{{ .dim = {}u, .decl = {}, .intersect = {}u, .negate = {}u, .first_item = {}u, .n_items = {}u }}",
                    select.dim,
                    select.decl.map_or(-1, i64::from),
                    u8::from(select.intersect),
                    u8::from(select.negate),
                    select.first_item,
                    select.n_items
                )
            })
            .collect(),
    );
    let mut boxes = Vec::new();
    let mut box_selects = Vec::new();
    let mut bins = Vec::with_capacity(cross.bins.len());
    for bin in &cross.bins {
        let first_box = boxes.len();
        for conjunction in &bin.boxes {
            boxes.push(format!(
                "{{ .first_select = {}u, .n_selects = {}u }}",
                box_selects.len(),
                conjunction.len()
            ));
            box_selects.extend(conjunction.iter().map(|select| format!("{select}u")));
        }
        bins.push(format!(
            "{{ .name = {}, .site = {}, .kind = {}u, .guard = {}, .first_box = {first_box}u, .n_boxes = {}u }}",
            c_string_literal(&bin.name),
            c_string_literal(&bin.site),
            bin.kind.code(),
            bin.guard.map_or(-1, i64::from),
            bin.boxes.len()
        ));
    }
    let n_boxes = boxes.len();
    let boxes = static_array(out, "llg_cov_box_t", &format!("{prefix}_boxes"), boxes);
    let box_selects = static_array(
        out,
        "uint32_t",
        &format!("{prefix}_box_selects"),
        box_selects,
    );
    let bins = static_array(out, "llg_cov_xbin_t", &format!("{prefix}_xbins"), bins);
    format!(
        "{{ .name = {}, .site = {}, .n_dims = {}u, .dims = {dims}, .n_selects = {}u, .selects = {selects}, .items = {items}, .n_boxes = {n_boxes}u, .boxes = {boxes}, .box_selects = {box_selects}, .n_bins = {}u, .bins = {bins}, .dynamic = {}u }}",
        c_string_literal(&cross.name),
        c_string_literal(&cross.site),
        cross.points.len(),
        cross.selects.len(),
        cross.bins.len(),
        u8::from(cross.dynamic()),
    )
}

/// The transition tables of one coverpoint; returns the table's name.
fn transition_tables(out: &mut String, prefix: &str, tables: &IrCoverTransitions) -> String {
    let u64_rows = |values: &[u64]| {
        values
            .iter()
            .map(|value| format!("UINT64_C({value})"))
            .collect::<Vec<_>>()
    };
    let u32_rows = |values: &[u32]| {
        values
            .iter()
            .map(|value| format!("{value}u"))
            .collect::<Vec<_>>()
    };
    let bounds = static_array(
        out,
        "uint64_t",
        &format!("{prefix}_tbounds"),
        u64_rows(&tables.bounds),
    );
    let accept = static_array(
        out,
        "uint64_t",
        &format!("{prefix}_taccept"),
        u64_rows(&tables.accept),
    );
    let steps = static_array(
        out,
        "llg_cov_step_t",
        &format!("{prefix}_tsteps"),
        tables
            .steps
            .iter()
            .map(|step| {
                format!(
                    "{{ .repeat = {}u, .last = {}u, .lo = {}u, .hi = {}u, .state = {}u, .set = {}u }}",
                    step.repeat.code(),
                    u8::from(step.last),
                    step.lo,
                    step.hi,
                    step.state,
                    step.set
                )
            })
            .collect(),
    );
    let sets = static_array(
        out,
        "llg_cov_tset_t",
        &format!("{prefix}_tsets"),
        tables
            .sets
            .iter()
            .map(|set| {
                format!(
                    "{{ .bin = {}u, .first_step = {}u, .n_steps = {}u }}",
                    set.bin, set.first_step, set.steps
                )
            })
            .collect(),
    );
    let start_index = static_array(
        out,
        "uint32_t",
        &format!("{prefix}_tstart_index"),
        u32_rows(&tables.start_index),
    );
    let start_sets = static_array(
        out,
        "uint32_t",
        &format!("{prefix}_tstart_sets"),
        u32_rows(&tables.start_sets),
    );
    let bins = static_array(
        out,
        "llg_cov_tbin_t",
        &format!("{prefix}_tbins"),
        tables
            .bins
            .iter()
            .map(|bin| {
                format!(
                    "{{ .name = {}, .site = {}, .kind = {}u, .array = {}u, .guard = {}, .coverable = UINT64_C({}) }}",
                    c_string_literal(&bin.name),
                    c_string_literal(&bin.site),
                    bin.kind.code(),
                    u8::from(bin.array),
                    bin.guard.map_or(-1, i64::from),
                    bin.coverable
                )
            })
            .collect(),
    );
    let overlaps = static_array(
        out,
        "uint32_t",
        &format!("{prefix}_toverlaps"),
        tables
            .overlaps
            .iter()
            .flat_map(|(a, b)| [format!("{a}u"), format!("{b}u")])
            .collect(),
    );
    // Values read from slots: the step items each instance resolves. Only
    // such tables name the fields, so constant tables keep their text.
    let dynamic = if tables.step_items.is_empty() {
        String::new()
    } else {
        let items = static_array(
            out,
            "llg_cov_item_t",
            &format!("{prefix}_titems"),
            item_rows(&tables.items),
        );
        let step_items = static_array(
            out,
            "uint32_t",
            &format!("{prefix}_tstep_items"),
            u32_rows(&tables.step_items),
        );
        format!(", .items = {items}, .step_items = {step_items}")
    };
    let name = format!("{prefix}_trans");
    out.push_str(&format!(
        "static const llg_cov_trans_t {name} = {{ .n_classes = {}u, .bounds = {bounds}, .words = {}u, .accept = {accept}, .n_steps = {}u, .steps = {steps}, .n_sets = {}u, .sets = {sets}, .start_index = {start_index}, .start_sets = {start_sets}, .n_states = {}u, .window = {}u, .n_bins = {}u, .bins = {bins}, .default_bin = {}, .n_overlaps = {}u, .overlaps = {overlaps}{dynamic} }};\n",
        tables.bounds.len(),
        tables.words,
        tables.steps.len(),
        tables.sets.len(),
        tables.states,
        tables.window,
        tables.bins.len(),
        tables.default_bin.map_or(-1, i64::from),
        tables.overlaps.len()
    ));
    format!("&{name}")
}

/// The class table of a coverpoint wider than 64 bits; returns its address.
fn wide_table(out: &mut String, prefix: &str, table: &crate::sim::ir::IrCoverWide) -> String {
    let segments = static_array(
        out,
        "llg_cov_wide_seg_t",
        &format!("{prefix}_wseg"),
        table
            .bounds
            .iter()
            .zip(&table.bases)
            .zip(&table.exact)
            .map(|((bound, base), exact)| {
                format!(
                    "{{ {{ UINT64_C({}), UINT64_C({}) }}, UINT64_C({base}), {}u }}",
                    *bound as u64,
                    (*bound >> 64) as u64,
                    u8::from(*exact)
                )
            })
            .collect(),
    );
    let name = format!("{prefix}_wide");
    out.push_str(&format!(
        "static const llg_cov_wide_t {name} = {{ .width = {}u, .is_signed = {}u, .n_segments = {}u, .segments = {segments} }};\n",
        table.width,
        u8::from(table.signed),
        table.bounds.len()
    ));
    format!("&{name}")
}

/// Static metadata of every covergroup; nothing for a model without one.
pub(in crate::sim::emit_c) fn tables(model: &IrModel, out: &mut String) {
    for (index, coverage_type) in model.coverage_types.iter().enumerate() {
        let name = type_name(index);
        let items = static_array(
            out,
            "llg_cov_type_decl_t",
            &format!("{name}_items"),
            coverage_type
                .items
                .iter()
                .map(|item| {
                    format!(
                        "{{ INT64_C({}), INT64_C({}), {} }}",
                        item.weight,
                        item.goal,
                        comment(&item.comment)
                    )
                })
                .collect(),
        );
        // Current values start at the declared ones (19.7.1).
        out.push_str(&format!(
            "static LLG_MAYBE_UNUSED llg_cov_type_t {name} = {{ .name = {}, .weight = INT64_C({weight}), .merge = {merge}u, .strobe = {}u, .declared_weight = INT64_C({weight}), .declared_merge = {merge}u, .goal = INT64_C({goal}), .declared_goal = INT64_C({goal}), .declared_comment = {}, .n_items = {}u, .declared_items = {items} }};\n",
            c_string_literal(&coverage_type.name),
            u8::from(coverage_type.strobe),
            comment(&coverage_type.comment),
            coverage_type.items.len(),
            weight = coverage_type.weight,
            merge = u8::from(coverage_type.merge),
            goal = coverage_type.goal,
        ));
    }
    for (index, group) in model.covergroups.iter().enumerate() {
        let prefix = group_name(index);
        let mut points = Vec::with_capacity(group.points.len());
        let mut wide = Vec::with_capacity(group.points.len());
        for (point_index, point) in group.points.iter().enumerate() {
            let point_prefix = format!("{prefix}_{point_index}");
            wide.push(point.wide.as_ref().map_or_else(
                || "NULL".to_owned(),
                |table| wide_table(out, &point_prefix, table),
            ));
            let (kind, keys) = match &point.automatic {
                IrCoverAutomatic::Auto => ("LLG_COV_POINT_AUTO", None),
                IrCoverAutomatic::Enum(keys) => ("LLG_COV_POINT_ENUM", Some(keys)),
                IrCoverAutomatic::None => ("LLG_COV_POINT_EXPLICIT", None),
            };
            let keys_name = match keys {
                Some(keys) => {
                    out.push_str(&format!(
                        "static const uint64_t {point_prefix}_keys[] = {{ {} }};\n",
                        keys.iter()
                            .map(|key| format!("UINT64_C({key})"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                    format!("{point_prefix}_keys")
                }
                None => "NULL".to_owned(),
            };
            let items_name = static_array(
                out,
                "llg_cov_item_t",
                &format!("{point_prefix}_items"),
                item_rows(&point.items),
            );
            let bins_name = if point.bins.is_empty() {
                "NULL".to_owned()
            } else {
                let rows = point
                    .bins
                    .iter()
                    .map(|bin| {
                        let (shape, count_is_slot, count) = match bin.shape {
                            IrCoverBinShape::Scalar => ("LLG_COV_SHAPE_SCALAR", 0, 0),
                            IrCoverBinShape::PerValue => ("LLG_COV_SHAPE_PER_VALUE", 0, 0),
                            IrCoverBinShape::Count(IrCoverCount::Const(count)) => {
                                ("LLG_COV_SHAPE_COUNT", 0, count)
                            }
                            IrCoverBinShape::Count(IrCoverCount::Slot(slot)) => {
                                ("LLG_COV_SHAPE_COUNT", 1, u64::from(slot))
                            }
                        };
                        format!(
                            "{{ .name = {}, .site = {}, .kind = {}u, .shape = {shape}, .count_is_slot = {count_is_slot}u, .guard = {}, .count = UINT64_C({count}), .first_item = {}u, .n_items = {}u }}",
                            c_string_literal(&bin.name),
                            c_string_literal(&bin.site),
                            bin.kind.code(),
                            bin.guard.map_or(-1, i64::from),
                            bin.first_item,
                            bin.n_items
                        )
                    })
                    .collect::<Vec<_>>();
                out.push_str(&format!(
                    "static const llg_cov_bin_t {point_prefix}_bins[] = {{\n    {}\n}};\n",
                    rows.join(",\n    ")
                ));
                format!("{point_prefix}_bins")
            };
            let trans = point.transitions.as_ref().map_or_else(
                || "NULL".to_owned(),
                |tables| transition_tables(out, &point_prefix, tables),
            );
            points.push(format!(
                "{{ .name = {}, .site = {}, .width = {}u, .is_signed = {}u, .kind = {kind}, .dynamic = {}u, .n_keys = {}u, .keys = {keys_name}, .n_bins = {}u, .bins = {bins_name}, .items = {items_name}, .trans = {trans}, .crossed = {}u }}",
                c_string_literal(&point.name),
                c_string_literal(&point.site),
                point.width,
                u8::from(point.signed),
                u8::from(point.dynamic()),
                keys.map_or(0, Vec::len),
                point.bins.len(),
                u8::from(point.crossed),
            ));
        }
        let crosses = group
            .crosses
            .iter()
            .enumerate()
            .map(|(index, cross)| cross_tables(out, &format!("{prefix}_x{index}"), cross))
            .collect::<Vec<_>>();
        let crosses_name = static_array(
            out,
            "llg_cov_cross_t",
            &format!("{prefix}_crosses"),
            crosses,
        );
        let points_name = if points.is_empty() {
            "NULL".to_owned()
        } else {
            out.push_str(&format!(
                "static const llg_cov_point_t {prefix}_points[] = {{\n    {}\n}};\n",
                points.join(",\n    ")
            ));
            format!("{prefix}_points")
        };
        let strobe = match group.strobe {
            None => "NULL".to_owned(),
            Some(function) => {
                // The Postponed flush calls the formal-free sample method
                // with only its receiver, at recursion depth zero.
                let sample = &model.funcs[function].c_name;
                let trampoline = format!("{prefix}_strobe");
                out.push_str(&format!(
                    "static void {sample}(void * _this, int32_t depth);\nstatic void {trampoline}(void* object) {{ {sample}(object, 0); }}\n"
                ));
                trampoline
            }
        };
        // Only a group with a coverpoint wider than 64 bits names the
        // field, so other groups keep their text.
        let wide = if group.points.iter().any(|point| point.wide.is_some()) {
            out.push_str(&format!(
                "static const llg_cov_wide_t* const {prefix}_wide[] = {{ {} }};\n",
                wide.join(", ")
            ));
            format!(", .wide = {prefix}_wide")
        } else {
            String::new()
        };
        out.push_str(&format!(
            "// Unreferenced when every handle of the group stays null.\nstatic LLG_MAYBE_UNUSED llg_cov_group_t {prefix} = {{ .name = {}, .path = {}, .n_points = {}u, .points = {points_name}, .n_crosses = {}u, .crosses = {crosses_name}, .n_slots = {}u, .type = &{}, .strobe_sample = {strobe}{wide} }};\n",
            c_string_literal(&group.name),
            c_string_literal(&group.path),
            group.points.len(),
            group.crosses.len(),
            group.slots,
            type_name(group.coverage_type)
        ));
    }
    if model.coverage_types.is_empty() {
        return;
    }
    // The database schema and the option reset of llg_rt_cleanup (19.9).
    let groups = (0..model.covergroups.len())
        .map(|index| format!("&{}", group_name(index)))
        .collect::<Vec<_>>();
    let types = (0..model.coverage_types.len())
        .map(|index| format!("&{}", type_name(index)))
        .collect::<Vec<_>>();
    if !groups.is_empty() {
        out.push_str(&format!(
            "static llg_cov_group_t* const llg_model_cov_groups[] = {{ {} }};\n",
            groups.join(", ")
        ));
    }
    out.push_str(&format!(
        "static llg_cov_type_t* const llg_model_cov_types[] = {{ {} }};\n",
        types.join(", ")
    ));
}

/// The assertion coverage item and instance tables (IEEE 1800-2009
/// 40.2.2, 40.3.2), present only in models that keep them. Items carry
/// their runtime counters, zeroed by `llg_acov_model`.
pub(in crate::sim::emit_c) fn assertion_tables(model: &IrModel, out: &mut String) {
    let Some(table) = &model.assertion_coverage else {
        return;
    };
    let index = |instance: Option<u32>| instance.map_or(-1, i64::from);
    if !table.items.is_empty() {
        let rows = table
            .items
            .iter()
            .map(|item| {
                format!(
                    "{{ .identity = UINT64_C({}), .name = {}, .full_name = {}, .file = {}, .line = {}u, .column = {}u, .end_line = {}u, .end_column = {}u, .code = {}u, .instance = {}, .kind = {}, .form = {} }}",
                    item.identity,
                    c_string_literal(&item.name),
                    c_string_literal(&item.full_name),
                    item.file
                        .as_deref()
                        .map_or_else(|| "NULL".to_owned(), c_string_literal),
                    item.line,
                    item.column,
                    item.end_line,
                    item.end_column,
                    item.code.map_or(0, |code| u64::from(code) + 1),
                    index(item.instance),
                    item.kind.runtime_name(),
                    item.form.runtime_name()
                )
            })
            .collect::<Vec<_>>();
        out.push_str(&format!(
            "static llg_acov_item_t llg_model_acov_items[] = {{\n    {}\n}};\n",
            rows.join(",\n    ")
        ));
    }
    let rows = table
        .instances
        .iter()
        .map(|instance| {
            format!(
                "{{ .path = {}, .definition = {}, .parent = {} }}",
                c_string_literal(&instance.path),
                c_string_literal(&instance.definition),
                index(instance.parent)
            )
        })
        .collect::<Vec<_>>();
    static_array(out, "llg_acov_instance_t", "llg_model_acov_instances", rows);
}

/// The FSM coverage table (IEEE 1800-2009 40.4, 40.5.3): per FSM its state
/// parts, states and visit counters. Only a model with FSMs has one, so
/// every other model is generated unchanged.
pub(in crate::sim::emit_c) fn fsm_tables(model: &IrModel, out: &mut String) {
    let Some(table) = &model.assertion_coverage else {
        return;
    };
    if table.fsms.is_empty() {
        return;
    }
    let mut rows = Vec::with_capacity(table.fsms.len());
    for (index, fsm) in table.fsms.iter().enumerate() {
        let parts = fsm
            .parts
            .iter()
            .map(|part| {
                format!(
                    "{{ {}, {}u, {}u }}",
                    fsm_storage(model, part.signal),
                    part.lsb,
                    part.width
                )
            })
            .collect::<Vec<_>>();
        out.push_str(&format!(
            "static const llg_fcov_part_t llg_model_fcov_parts_{index}[] = {{ {} }};\n",
            parts.join(", ")
        ));
        let states = fsm
            .states
            .iter()
            .map(|state| {
                format!(
                    "{{ {}, UINT64_C({}) }}",
                    c_string_literal(&state.name),
                    state.value
                )
            })
            .collect::<Vec<_>>();
        out.push_str(&format!(
            "static const llg_fcov_state_t llg_model_fcov_states_{index}[] = {{ {} }};\n\
             static uint64_t llg_model_fcov_visits_{index}[{}];\n",
            states.join(", "),
            fsm.states.len()
        ));
        let (expression, select, left, right) = match &fsm.expression {
            IrFsmExpression::Signal(name) => (c_string_literal(name), 0, 0, 0),
            IrFsmExpression::Select(name, left, right) => {
                (c_string_literal(name), 1, *left, *right)
            }
            IrFsmExpression::Concatenation => ("NULL".to_owned(), 0, 0, 0),
        };
        rows.push(format!(
            "{{ .name = {}, .full_name = {}, .expression = {expression}, .select_left = INT64_C({left}), .select_right = INT64_C({right}), .select = {select}u, .file = {}, .line = {}u, .column = {}u, .instance = {}, .size = {}u, .n_parts = {}u, .n_states = {}u, .parts = llg_model_fcov_parts_{index}, .states = llg_model_fcov_states_{index}, .visits = llg_model_fcov_visits_{index}, .current = -1 }}",
            c_string_literal(&fsm.name),
            c_string_literal(&fsm.full_name),
            c_string_literal(&fsm.file),
            fsm.line,
            fsm.column,
            fsm.instance,
            fsm.width,
            fsm.parts.len(),
            fsm.states.len()
        ));
    }
    out.push_str(&format!(
        "static llg_fcov_fsm_t llg_model_fcov_fsms[] = {{\n    {}\n}};\n",
        rows.join(",\n    ")
    ));
}

/// The model-wide statement counter array: entity `k` counts in
/// `llg_scov[k]`, so a shared body indexes it with one instance-record base.
const STATEMENT_COUNTERS: &str = "llg_scov";

/// The statement coverage counters and entity table (IEEE 1800-2009
/// 40.2.2): one `uint64_t` per statement entity in one array, which the
/// statement's generated code increments, and the entities' positions
/// packed into a blob the runtime decodes on the first coverage query
/// (`llg_scov_packed_t`). Emitted before the bodies that count; empty
/// without statement coverage.
pub(in crate::sim::emit_c) fn statement_tables(model: &IrModel, out: &mut String) {
    let Some(table) = &model.assertion_coverage else {
        return;
    };
    if table.statements.is_empty() {
        return;
    }
    out.push_str(&format!(
        "static uint64_t {STATEMENT_COUNTERS}[{}];\n",
        table.statements.len()
    ));
    let mut pack = Pack::default();
    encode_statement_items(&table.statements, &mut pack);
    let items = pack.take_stream();
    let mut payload = Vec::with_capacity(pack.pool().len() + items.len());
    payload.extend_from_slice(pack.pool());
    payload.extend_from_slice(&items);
    let (chunks, rows) = render_rows(&payload, "llg_scov_pack_chunks", "LLG_SCOV_PACK_ROW", out);
    out.push_str(&format!(
        "static const llg_scov_packed_t llg_scov_pack = {{ {chunks}, {rows}u, UINT64_C({}), UINT64_C({}) }};\n",
        pack.pool().len(),
        items.len()
    ));
}

/// The item stream of the statement entities, in entity order (decoded by
/// `llg_scov_unpack` in `coverage/code.c`). Per entity: the file as 0
/// (the previous entity's) or its pool offset + 1, then zigzag deltas of
/// the line, the column, the VPI code row + 1 (0: none) and the instance
/// (-1: `$root`) from the previous entity, which starts at all zero and
/// instance -1. Consecutive entities of one body mostly share their file
/// and instance and have nearby lines, so most fields are one character.
pub(in crate::sim::emit_c) fn encode_statement_items(items: &[IrStatementItem], pack: &mut Pack) {
    let mut file: Option<&str> = None;
    let (mut line, mut column, mut code, mut instance) = (0i64, 0i64, 0i64, -1i64);
    for item in items {
        if file == Some(item.file.as_str()) {
            pack.uint(0);
        } else {
            pack.string(Some(&item.file));
            file = Some(&item.file);
        }
        let next_code = item.code.map_or(0, |code| i64::from(code) + 1);
        let next_instance = item.instance.map_or(-1, i64::from);
        pack.int(i64::from(item.line) - line);
        pack.int(i64::from(item.column) - column);
        pack.int(next_code - code);
        pack.int(next_instance - instance);
        line = i64::from(item.line);
        column = i64::from(item.column);
        code = next_code;
        instance = next_instance;
    }
}

/// The toggle coverage signal table (IEEE 1800-2009 40.2.2): per packed
/// net or variable its storage, name, instance, width and catalog row.
/// Emitted after the signal storage; empty without toggle coverage.
pub(in crate::sim::emit_c) fn toggle_tables(model: &IrModel, out: &mut String) {
    let Some(table) = &model.assertion_coverage else {
        return;
    };
    if table.toggles.is_empty() {
        return;
    }
    let rows = table
        .toggles
        .iter()
        .map(|toggle| {
            format!(
                "{{ {}, {}, {}, {}u, {} }}",
                fsm_storage(model, toggle.signal),
                c_string_literal(&toggle.full_name),
                toggle.instance,
                toggle.width,
                toggle.object.map_or(-1, |row| row as i64)
            )
        })
        .collect::<Vec<_>>();
    out.push_str(&format!(
        "static const llg_tcov_signal_t llg_model_tcov_signals[] = {{\n    {}\n}};\n",
        rows.join(",\n    ")
    ));
}

/// The startup call that binds the toggle table and, when the design
/// requests toggle coverage, starts it from the values after the storage
/// initializers; empty without toggle coverage.
pub(in crate::sim::emit_c) fn toggle_startup(model: &IrModel) -> String {
    match &model.assertion_coverage {
        Some(table) if !table.toggles.is_empty() => format!(
            "    llg_tcov_model(llg_model_tcov_signals, {}u, {});\n",
            table.toggles.len(),
            u8::from(table.toggle_started)
        ),
        _ => String::new(),
    }
}

/// The packed storage a state part reads: an optimizer alias shares its
/// target's storage, which is where the writes publish.
fn fsm_storage(model: &IrModel, signal: usize) -> String {
    let mut current = signal;
    for _ in 0..=model.signals.len() {
        match model.signals.get(current).and_then(|signal| signal.alias) {
            Some(alias) => current = alias,
            None => break,
        }
    }
    model
        .signals
        .get(current)
        .map_or_else(|| "NULL".to_owned(), |signal| format!("&{}", signal.c_name))
}

/// The startup call that binds the FSM table and takes each FSM's initial
/// state, after the storage initializers; empty for a model without FSMs.
pub(in crate::sim::emit_c) fn fsm_startup(model: &IrModel) -> String {
    match &model.assertion_coverage {
        Some(table) if !table.fsms.is_empty() => format!(
            "    llg_fcov_model(llg_model_fcov_fsms, {}u);\n",
            table.fsms.len()
        ),
        _ => String::new(),
    }
}

/// The startup calls that register the model's coverage declarations and
/// assertion coverage tables; empty for a model without either.
pub(in crate::sim::emit_c) fn startup(model: &IrModel) -> String {
    let mut out = String::new();
    if !model.coverage_types.is_empty() {
        let groups = if model.covergroups.is_empty() {
            "NULL"
        } else {
            "llg_model_cov_groups"
        };
        out.push_str(&format!(
            "    llg_cov_model({groups}, {}u, llg_model_cov_types, {}u);\n",
            model.covergroups.len(),
            model.coverage_types.len()
        ));
    }
    if let Some(table) = &model.assertion_coverage {
        // Before the assertions register: each binds its item by identity.
        out.push_str(&format!(
            "    llg_acov_model({}, {}u, {}, {}u);\n",
            if table.items.is_empty() {
                "NULL"
            } else {
                "llg_model_acov_items"
            },
            table.items.len(),
            if table.instances.is_empty() {
                "NULL"
            } else {
                "llg_model_acov_instances"
            },
            table.instances.len()
        ));
        // Before any process runs: every statement counts from here.
        if !table.statements.is_empty() {
            out.push_str(&format!(
                "    llg_scov_model({STATEMENT_COUNTERS}, {}u, &llg_scov_pack, {});\n",
                table.statements.len(),
                u8::from(table.statement_started)
            ));
        }
    }
    out
}

/// The model storage that counts statement entity `entity`. Body sharing
/// (`model/sharing.rs`) recognizes this form: a shared body indexes the
/// array from an instance-record base.
pub(in crate::sim::emit_c) fn statement_counter(entity: u32) -> String {
    format!("{STATEMENT_COUNTERS}[{entity}]")
}

/// The name of the statement counter array (`model/sharing.rs`).
pub(in crate::sim::emit_c) fn statement_counters() -> &'static str {
    STATEMENT_COUNTERS
}

fn point_index(point: Option<u32>) -> String {
    point.map_or_else(|| "-1".to_owned(), |point| format!("{point}"))
}

impl Frame<'_, '_> {
    pub(super) fn coverage_statement(&mut self, operation: &IrCoverageStmt) -> Result<(), String> {
        match operation {
            // One counter per statement entity, model storage that body
            // sharing passes as an operand (coverage/statements.c).
            IrCoverageStmt::StatementHit { entity } => {
                self.line(format!("++{};", statement_counter(*entity)));
            }
            IrCoverageStmt::Create { group, target } => {
                let address = self.native_lookup(target, NativeKind::Chandle)?.address;
                self.line(format!(
                    "*({address}) = llg_cov_new(&{});",
                    group_name(*group)
                ));
            }
            IrCoverageStmt::Option {
                record,
                point,
                option,
                value,
                site,
            } => {
                let record = self.chandle(record)?;
                let record = self.scalar("void*", record);
                let value = self.expression(value)?;
                self.line(format!(
                    "llg_cov_option({record}, {}, {}u, {}, {});",
                    point_index(*point),
                    option.code(),
                    value.code,
                    c_string_literal(site)
                ));
                self.discard(value);
            }
            IrCoverageStmt::Text {
                record,
                point,
                which,
                value,
            } => {
                let record = self.chandle(record)?;
                let record = self.scalar("void*", record);
                let value = self.string(value)?;
                self.line(format!(
                    "llg_cov_text({record}, {}, {}u, {});",
                    point_index(*point),
                    which.code(),
                    value.take_string()
                ));
                self.native_discard(value);
            }
            IrCoverageStmt::TypeOption {
                coverage_type,
                point,
                option,
                value,
                site,
            } => {
                let value = self.expression(value)?;
                self.line(format!(
                    "llg_cov_type_option(&{}, {}, {}u, {}, {});",
                    type_name(*coverage_type),
                    point_index(*point),
                    option.code(),
                    value.code,
                    c_string_literal(site)
                ));
                self.discard(value);
            }
            IrCoverageStmt::TypeText {
                coverage_type,
                point,
                value,
            } => {
                let value = self.string(value)?;
                self.line(format!(
                    "llg_cov_type_text(&{}, {}, {});",
                    type_name(*coverage_type),
                    point_index(*point),
                    value.take_string()
                ));
                self.native_discard(value);
            }
            IrCoverageStmt::SetDbName { name } => {
                let name = self.string(name)?;
                self.line(format!("llg_cov_set_db_name({});", name.take_string()));
                self.native_discard(name);
            }
            IrCoverageStmt::LoadDb { name, site } => {
                let name = self.string(name)?;
                self.line(format!(
                    "llg_cov_load_db({}, {});",
                    name.take_string(),
                    c_string_literal(site)
                ));
                self.native_discard(name);
            }
            IrCoverageStmt::Slot {
                record,
                slot,
                value,
            } => {
                let record = self.chandle(record)?;
                let record = self.scalar("void*", record);
                let value = self.expression(value)?;
                self.line(format!("llg_cov_slot({record}, {slot}u, {});", value.code));
                self.discard(value);
            }
            IrCoverageStmt::Ready { record, resolve } => {
                let record = self.chandle(record)?;
                self.line(format!("llg_cov_ready({record});"));
                // Only such groups name it, so other models keep their text.
                if *resolve {
                    self.line(format!("llg_cov_resolve_transitions({record});"));
                }
            }
            IrCoverageStmt::Register { group, object } => {
                let object = self.chandle(object)?;
                self.line(format!(
                    "llg_cov_register(&{}, {object});",
                    group_name(*group)
                ));
            }
            IrCoverageStmt::Sample {
                record,
                guards,
                points,
                crosses,
            } => {
                let record = self.chandle(record)?;
                let record = self.scalar("void*", record);
                // Bin guards are evaluated once per sample, before any value
                // is counted (19.5).
                let guard_array = if guards.is_empty() {
                    "NULL".to_owned()
                } else {
                    let array = self.declare_array("uint8_t", "cov_guards", guards.len());
                    for (index, guard) in guards.iter().enumerate() {
                        let condition = self.condition(guard)?;
                        self.line(format!("{array}[{index}] = (uint8_t)({condition});"));
                    }
                    array
                };
                if !crosses.is_empty() {
                    // Crosses read the bins this sample's coverpoints count.
                    self.line(format!("llg_cov_sample_begin({record});"));
                }
                for sample in points {
                    // The value is evaluated only when its guard holds.
                    let guarded = match &sample.iff {
                        Some(iff) => {
                            let condition = self.condition(iff)?;
                            self.line(format!("if ({condition}) {{"));
                            true
                        }
                        None => false,
                    };
                    // A plain read is passed by address without a copy;
                    // the borrow ends with the call.
                    let value = self.operand(&sample.value)?;
                    // A coverpoint wider than 64 bits maps its value to a key.
                    let hit = if sample.wide.is_some() {
                        "llg_cov_hit_wide"
                    } else {
                        "llg_cov_hit"
                    };
                    self.line(format!(
                        "{hit}({record}, {}u, {}, {guard_array});",
                        sample.point,
                        value.address()
                    ));
                    self.discard(value);
                    if guarded && sample.history {
                        // A skipped sample ends the sequences in progress
                        // (decision S45-D9).
                        self.line("} else {");
                        self.line(format!("llg_cov_skip({record}, {}u);", sample.point));
                        self.line("}");
                    } else if guarded {
                        self.line("}");
                    }
                }
                for cross in crosses {
                    let guarded = match &cross.iff {
                        Some(iff) => {
                            let condition = self.condition(iff)?;
                            self.line(format!("if ({condition}) {{"));
                            true
                        }
                        None => false,
                    };
                    self.line(format!(
                        "llg_cov_cross_hit({record}, {}u, {guard_array});",
                        cross.cross
                    ));
                    if guarded {
                        self.line("}");
                    }
                }
            }
            IrCoverageStmt::Control {
                record,
                point,
                start,
            } => {
                let record = self.chandle(record)?;
                self.line(format!(
                    "llg_cov_control({record}, {}, {});",
                    point_index(*point),
                    u8::from(*start)
                ));
            }
            IrCoverageStmt::SampleRegistered {
                group,
                strobe: true,
                ..
            } => {
                self.line(format!(
                    "llg_cov_strobe_registered(&{});",
                    group_name(*group)
                ));
            }
            IrCoverageStmt::SampleRegistered {
                group,
                function,
                depth,
                strobe: false,
            } => {
                let group = group_name(*group);
                self.begin_block(&[]);
                let index = self.scalar("size_t", "0".to_owned());
                let object = format!("_llg_cov_object_{index}");
                let binding = self.native_local(&object, NativeKind::Chandle);
                self.line(format!("while ({index} < llg_cov_registered(&{group})) {{"));
                self.line(format!(
                    "*({}) = llg_cov_registered_at(&{group}, {index}++);",
                    binding.address
                ));
                let mut call = IrCall::new(*function, Vec::new(), *depth, Vec::new(), Vec::new());
                call.receiver = Some(IrChandleExpr::LocalRead(object));
                self.call_statement(&call)?;
                self.line("}");
                self.end_block();
            }
            IrCoverageStmt::Watch {
                object,
                waiter,
                label,
            } => {
                let object = self.chandle(object)?;
                let frame = self.declare(
                    "llg_frame_t*",
                    "watch_frame",
                    "llg_frame_new(1ULL)".to_owned(),
                );
                self.line(format!("llg_frame_capture_opaque({frame}, 0u, {object});"));
                self.line(format!(
                    "llg_spawn_owned_with_frame(&{waiter}_desc, {}, {frame});",
                    c_string_literal(label)
                ));
                self.line(format!("llg_frame_release({frame});"));
            }
            IrCoverageStmt::SampleInstance {
                group,
                record,
                strobe: true,
                object,
                ..
            } => {
                let record = self.chandle(record)?;
                let object = self.chandle(object)?;
                self.line(format!(
                    "llg_cov_strobe(&{}, {record}, {object});",
                    group_name(*group)
                ));
            }
            IrCoverageStmt::SampleInstance {
                record,
                object,
                function,
                depth,
                strobe: false,
                ..
            } => {
                // A stopped instance skips the whole sample (19.8 stop()).
                self.begin_block(&[]);
                let record = self.chandle(record)?;
                self.line(format!("if (llg_cov_sampling({record})) {{"));
                let mut call = IrCall::new(*function, Vec::new(), *depth, Vec::new(), Vec::new());
                call.receiver = Some(object.clone());
                self.call_statement(&call)?;
                self.line("}");
                self.end_block();
            }
        }
        Ok(())
    }

    pub(super) fn coverage_query(&mut self, query: &IrCoverageQuery) -> Result<Value, String> {
        let (width, signed) = query.result_type();
        let code = match query {
            IrCoverageQuery::Instance { record, point } => {
                let record = self.chandle(record)?;
                format!("llg_cov_inst_coverage({record}, {})", point_index(*point))
            }
            IrCoverageQuery::Type {
                coverage_type,
                point,
            } => format!(
                "llg_cov_type_coverage(&{}, {})",
                type_name(*coverage_type),
                point_index(*point)
            ),
            IrCoverageQuery::Total => "llg_cov_total_coverage()".to_owned(),
            IrCoverageQuery::Option {
                record,
                point,
                option,
            } => {
                let record = self.chandle(record)?;
                format!(
                    "sv4_from_u64((uint64_t)llg_cov_option_get({record}, {}, {}u), {width}, {})",
                    point_index(*point),
                    option.code(),
                    u8::from(signed)
                )
            }
            IrCoverageQuery::TypeOption {
                coverage_type,
                point,
                option,
            } => format!(
                "sv4_from_u64((uint64_t)llg_cov_type_option_get(&{}, {}, {}u), {width}, {})",
                type_name(*coverage_type),
                point_index(*point),
                option.code(),
                u8::from(signed)
            ),
        };
        Ok(self.value(code, width, signed))
    }

    /// The two-argument coverage methods (19.8): the coverage, then the
    /// covered and total bin numbers stored into the `ref int` actuals.
    /// A coverage access function of 40.3.2: the integral arguments as
    /// value descriptors (the runtime rejects unknown bits), the scope as an
    /// instance index (-1 `$root`, -2 a definition name in `text`) and the
    /// database name of merge and save in `text`.
    pub(super) fn coverage_api(&mut self, call: &IrCoverageApiCall) -> Result<Value, String> {
        let mut values = Vec::with_capacity(call.args.len());
        for arg in &call.args {
            let value = self.expression(arg)?;
            if value.width == 0 {
                return Err("coverage access arguments must be integral".to_owned());
            }
            values.push(value);
        }
        let entries = values
            .iter()
            .map(|value| value.code.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let array = self.declare_array_init("sv4_t", "coverage_args", values.len(), &entries);
        let (instance, text) = match (&call.scope, &call.name) {
            (Some(IrCoverageScope::Instance(index)), _) => (i64::from(*index), None),
            (Some(IrCoverageScope::Root), _) => (-1, None),
            (Some(IrCoverageScope::Definition(name)), _) => (-2, Some(self.string(name)?)),
            (None, Some(name)) => (-1, Some(self.string(name)?)),
            (None, None) => return Err("coverage access function without operand".to_owned()),
        };
        let (text_code, has_text) = match &text {
            Some(text) => (text.take_string(), 1),
            None => ("(llg_string_t){0}".to_owned(), 0),
        };
        let result = self.value(
            format!(
                "sv4_from_i64((int64_t)llg_coverage_call({}, {array}, {}, {instance}, {text_code}, {has_text}, {}), 32)",
                call.function.runtime_name(),
                values.len(),
                c_string_literal(&call.site)
            ),
            32,
            true,
        );
        if let Some(text) = text {
            self.native_discard(text);
        }
        for value in values {
            self.discard(value);
        }
        Ok(result)
    }

    pub(super) fn coverage_counts(
        &mut self,
        query: &IrCoverageQuery,
        covered: &IrPlusArgTarget,
        total: &IrPlusArgTarget,
    ) -> Result<Value, String> {
        let (
            IrPlusArgTarget::Packed {
                lhs: covered_lhs, ..
            },
            IrPlusArgTarget::Packed { lhs: total_lhs, .. },
        ) = (covered, total)
        else {
            return Err("coverage bin counts need packed targets".to_owned());
        };
        let covered_count = self.scalar("int32_t", "0".to_owned());
        let total_count = self.scalar("int32_t", "0".to_owned());
        let code = match query {
            IrCoverageQuery::Instance { record, point } => {
                let record = self.chandle(record)?;
                format!(
                    "llg_cov_inst_coverage_counts({record}, {}, &{covered_count}, &{total_count})",
                    point_index(*point)
                )
            }
            IrCoverageQuery::Type {
                coverage_type,
                point,
            } => format!(
                "llg_cov_type_coverage_counts(&{}, {}, &{covered_count}, &{total_count})",
                type_name(*coverage_type),
                point_index(*point)
            ),
            _ => return Err("coverage bin counts need a coverage query".to_owned()),
        };
        let result = self.value(code, 0, true);
        for (lhs, count) in [(covered_lhs, &covered_count), (total_lhs, &total_count)] {
            let target = self.target(lhs)?;
            let value = self.value(
                format!("sv4_from_u64((uint64_t)(int64_t){count}, 32, 1)"),
                32,
                true,
            );
            self.store(&target, value, false, "0")?;
            self.release_target(target);
        }
        Ok(result)
    }

    /// A string option read (19.7, 19.7.1).
    pub(super) fn coverage_text(
        &mut self,
        query: &IrCoverageTextQuery,
    ) -> Result<super::native::NativeValue, String> {
        let code = match query {
            IrCoverageTextQuery::Instance {
                record,
                point,
                which,
            } => {
                let record = self.chandle(record)?;
                format!(
                    "llg_cov_text_get({record}, {}, {}u)",
                    point_index(*point),
                    which.code()
                )
            }
            IrCoverageTextQuery::Type {
                coverage_type,
                point,
            } => format!(
                "llg_cov_type_text_get(&{}, {})",
                type_name(*coverage_type),
                point_index(*point)
            ),
        };
        Ok(self.native_value(NativeKind::String, code))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::emit_c::model::vpi::pack::{parse_rows, Reader, PACK_ROW};

    fn item(
        file: &str,
        line: u32,
        column: u32,
        code: Option<u32>,
        instance: Option<u32>,
    ) -> IrStatementItem {
        IrStatementItem {
            identity: 0,
            instance,
            file: file.to_owned(),
            line,
            column,
            code,
        }
    }

    /// Mirror of `llg_scov_unpack` in `coverage/code.c`.
    fn decode(pool: &[u8], stream: &[u8], n: usize) -> Vec<(String, u32, u32, u32, i32)> {
        let mut reader = Reader {
            bytes: stream,
            at: 0,
        };
        let mut file = None;
        let (mut line, mut column, mut code, mut instance) = (0i64, 0i64, 0i64, -1i64);
        let mut items = Vec::new();
        for _ in 0..n {
            let offset = reader.uint().unwrap() as usize;
            if offset != 0 {
                let end = pool[offset - 1..]
                    .iter()
                    .position(|byte| *byte == 0)
                    .unwrap();
                file =
                    Some(String::from_utf8(pool[offset - 1..offset - 1 + end].to_vec()).unwrap());
            }
            line += reader.int().unwrap();
            column += reader.int().unwrap();
            code += reader.int().unwrap();
            instance += reader.int().unwrap();
            items.push((
                file.clone().unwrap(),
                u32::try_from(line).unwrap(),
                u32::try_from(column).unwrap(),
                u32::try_from(code).unwrap(),
                i32::try_from(instance).unwrap(),
            ));
        }
        assert_eq!(reader.at, stream.len(), "the stream is consumed exactly");
        items
    }

    #[test]
    fn statement_items_round_trip_through_the_blob() {
        let mut items = vec![
            item("", 0, 0, None, None),
            item("a/top.sv", 12, 5, Some(0), Some(0)),
            item("a/top.sv", 11, 9, Some(7), Some(0)),
            item(
                "b/leaf.sv",
                u32::MAX,
                u32::MAX,
                Some(u32::MAX - 1),
                Some(i32::MAX as u32),
            ),
            item("a/top.sv", 0, 1, None, None),
        ];
        // Enough entities to span several blob rows.
        for k in 0..3000u32 {
            items.push(item(
                "q\"uote\\??.sv",
                40 + k % 7,
                3,
                Some(k * 9),
                Some(k / 3),
            ));
        }
        let mut pack = Pack::default();
        encode_statement_items(&items, &mut pack);
        let stream = pack.take_stream();
        let mut out = String::new();
        let (chunks, rows) = render_rows(
            &[pack.pool(), &stream].concat(),
            "llg_scov_pack_chunks",
            "LLG_SCOV_PACK_ROW",
            &mut out,
        );
        assert_eq!(chunks, "&llg_scov_pack_chunks[0][0]");
        assert!(rows > 1);
        let payload = parse_rows(&out, "LLG_SCOV_PACK_ROW");
        let (pool, stream) = payload.split_at(pack.pool().len());
        let decoded = decode(pool, stream, items.len());
        for (item, decoded) in items.iter().zip(&decoded) {
            assert_eq!(
                (
                    item.file.clone(),
                    item.line,
                    item.column,
                    item.code.map_or(0, |code| code + 1),
                    item.instance.map_or(-1, |instance| instance as i32)
                ),
                *decoded
            );
        }
        // Repeated files and nearby lines take one character per field.
        assert!(stream.len() < items.len() * 7);
    }

    #[test]
    fn statement_row_width_matches_the_runtime_header() {
        let header = include_str!("../../rt/llg_rt.h");
        assert!(header.contains(&format!("#define LLG_SCOV_PACK_ROW {PACK_ROW}u")));
        let runtime = include_str!("../../rt/coverage/code.c");
        assert!(runtime.contains("The alphabet of src/sim/emit_c/model/vpi/pack.rs"));
    }
}
