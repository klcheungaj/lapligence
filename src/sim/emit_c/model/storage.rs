//! Storage.

use super::*;
use crate::IdSet;

/// Net records declared by one C declaration; only the text width changes.
const NET_DECLARATIONS_PER_LINE: usize = 8;

/// Signal globals plus collapsed inout-net group storage.
/// The published cells of every net array as data: one zero-initialized
/// `llg_net_alias_t` per cell (`llg_array_nets`, in array and cell order),
/// one row per cell naming its storage and its run of
/// `llg_array_net_parts`, which the model's storage start binds. A cell
/// costs a row and its parts instead of its own descriptor and part array.
pub(super) fn render_array_net_cells(model: &IrModel, out: &mut String) {
    let cells = model
        .arrays
        .iter()
        .map(|array| array.net_elements.len())
        .sum::<usize>();
    if cells == 0 {
        return;
    }
    let (mut rows, mut parts) = (String::new(), String::new());
    let mut part_count = 0usize;
    for array in &model.arrays {
        for (index, signal) in &array.net_elements {
            let signal = &model.signals[*signal];
            let bindings = if let Some((group, slot)) = signal.net_driver {
                (0..array.elem_width)
                    .map(|bit| crate::sim::ir::IrNetAliasBinding {
                        group,
                        slot,
                        signal_bit: bit,
                        group_bit: bit,
                    })
                    .collect::<Vec<_>>()
            } else {
                signal.net_alias.clone()
            };
            let (cell_parts, count) = render_alias_parts(model, &bindings);
            for part in cell_parts {
                parts.push_str(&format!("    {part},\n"));
            }
            rows.push_str(&format!(
                "    {{ &{}[{index}], {part_count}u, {count}u, {}u, {} }},\n",
                array.c_name,
                array.elem_width,
                u8::from(array.signed)
            ));
            part_count += count;
        }
    }
    out.push_str(&format!(
        "typedef struct {{ sv4_t* cell; uint32_t first_part; uint32_t n_parts; uint32_t width; int8_t is_signed; }} llg_array_net_cell_t;\n\
         static llg_net_alias_t llg_array_nets[{cells}];\n\
         static const llg_net_alias_part_t llg_array_net_parts[{part_count}] = {{\n{parts}}};\n\
         static const llg_array_net_cell_t llg_array_net_cells[{cells}] = {{\n{rows}}};\n"
    ));
}

/// Render alias-view bindings as run-length `llg_net_alias_part_t` rows.
/// Bindings that map consecutive view bits onto consecutive bits of the same
/// group driver slot share one `{ net, slot, signal_lsb, group_lsb, bit_count }`
/// row, so a declared view costs one row per contiguous run rather than one
/// per bit. Returns the initializers and their count.
pub(super) fn render_alias_parts(
    model: &IrModel,
    bindings: &[crate::sim::ir::IrNetAliasBinding],
) -> (Vec<String>, usize) {
    let mut ordered = bindings.iter().collect::<Vec<_>>();
    ordered.sort_by_key(|binding| (binding.group, binding.slot, binding.signal_bit));
    let mut runs: Vec<(usize, usize, u32, u32, u32)> = Vec::new();
    for binding in ordered {
        if let Some(run) = runs.last_mut() {
            if run.0 == binding.group
                && run.1 == binding.slot
                && run.2.checked_add(run.4) == Some(binding.signal_bit)
                && run.3.checked_add(run.4) == Some(binding.group_bit)
            {
                run.4 += 1;
                continue;
            }
        }
        runs.push((
            binding.group,
            binding.slot,
            binding.signal_bit,
            binding.group_bit,
            1,
        ));
    }
    let parts = runs
        .iter()
        .map(|(group, slot, signal_lsb, group_lsb, width)| {
            format!(
                "{{ &{}, {slot}, {signal_lsb}, {group_lsb}, {width} }}",
                model.net_group(*group).c_name
            )
        })
        .collect::<Vec<_>>();
    (parts, runs.len())
}

/// The C name of the static nonblocking shadow of the variable `c_name`
/// (`llg_nba_shadow_t`, [`IrModel::nba_shadows`]). The `llg_` prefix marks
/// a model global also for a static local (`_ls<instance>_<node>`), whose
/// name with a suffix would match no generated form.
pub(in crate::sim::emit_c) fn nba_shadow_name(c_name: &str) -> String {
    format!("llg_shadow_{c_name}")
}

/// The C name of the contents marker of an array that keeps one
/// ([`crate::sim::ir::IrArray::contents_marker`]).
pub(in crate::sim::emit_c) fn contents_marker_name(c_name: &str) -> String {
    format!("{c_name}_llg_contents_dep")
}

/// The address of the contents marker of `array` for a reader of the array
/// as a whole. An array without one declares none: a reader the marker
/// analysis missed fails here instead of waiting on nothing.
pub(in crate::sim::emit_c) fn contents_marker(
    array: &crate::sim::ir::IrArray,
) -> Result<String, String> {
    if array.contents_marker {
        Ok(format!("&{}", contents_marker_name(&array.c_name)))
    } else {
        Err(format!(
            "array {} is read as a whole but keeps no contents marker",
            array.hdl_name
        ))
    }
}

/// The C names of the declared variables that keep a nonblocking shadow,
/// each once, in signal order.
pub(in crate::sim::emit_c) fn nba_shadow_storage(model: &IrModel) -> Vec<&str> {
    let mut emitted = std::collections::HashSet::new();
    model
        .signals
        .iter()
        .enumerate()
        .filter(|(index, signal)| {
            model.nba_shadowed(*index)
                && signal.alias.is_none()
                && !signal.omit
                && emitted.insert(signal.c_name.as_str())
        })
        .map(|(_, signal)| signal.c_name.as_str())
        .collect()
}

/// The C names of the tables of shadows of array cells
/// ([`IrModel::nba_element_shadows`], named like a variable's shadow after
/// the array), with their entry counts, in array order.
pub(in crate::sim::emit_c) fn nba_element_shadow_tables(model: &IrModel) -> Vec<(String, u64)> {
    model
        .arrays
        .iter()
        .enumerate()
        .filter(|(_, array)| array.is_model_storage() && !array.sparse())
        .map(|(index, array)| {
            (
                nba_shadow_name(&array.c_name),
                model.nba_element_shadows(index).entries(array),
            )
        })
        .filter(|(_, entries)| *entries > 0)
        .collect()
}

pub(super) fn render_signal_decls(model: &IrModel, out: &mut String) {
    let mut emitted: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let cell_stored = model.cell_stored_signals();
    for (index, sig) in model.signals.iter().enumerate() {
        if sig.net_driver.is_some()
            || sig.alias.is_some()
            || (sig.omit && sig.net_alias.is_empty())
            || sig.net_view_part().is_some()
            || cell_stored[index]
            || !emitted.insert(sig.c_name.as_str())
        {
            // Net-group members: storage is emitted with its group; omitted
            // signals are pruned by `unused_storage`; one-run views read
            // their group and have no storage; a net-array cell is its
            // array's.
            continue;
        }
        match sig.ty {
            IrType::Real { .. } => out.push_str(&format!("double {} = 0.0;\n", sig.c_name)),
            IrType::Packed { .. } => {
                let init = "SV4_EMPTY";
                out.push_str(&format!("sv4_t {} = {init};\n", sig.c_name));
            }
        }
    }
    // The value of a shadow starts empty (all-zero bytes), like a variable.
    for name in nba_shadow_storage(model) {
        out.push_str(&format!(
            "static llg_nba_shadow_t {} = {{ .target = &{name} }};\n",
            nba_shadow_name(name)
        ));
    }
    // Net records are zero until `llg_net_layout` configures them at start
    // from their shape (`initialization.rs`), so a net costs one name here.
    let mut groups_emitted: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let names = model
        .net_groups
        .iter()
        .filter(|group| group.stored_cell.is_none() && groups_emitted.insert(group.c_name.as_str()))
        .map(|group| group.c_name.as_str())
        .collect::<Vec<_>>();
    for chunk in names.chunks(NET_DECLARATIONS_PER_LINE) {
        out.push_str(&format!("static llg_net_t {};\n", chunk.join(", ")));
    }
    // True net aliases retain their source storage for ABI/debug visibility,
    // while reads and sensitivity use the canonical resolved bits described by
    // these runtime descriptors.  Descriptors are emitted after all net
    // groups so every part can refer to its resolved group object.
    for (index, sig) in model.signals.iter().enumerate() {
        if sig.net_alias.is_empty() || sig.net_view_part().is_some() {
            continue;
        }
        let (parts, part_count) = render_alias_parts(model, &sig.net_alias);
        let parts = parts.join(", ");
        let visible = "SV4_EMPTY";
        out.push_str(&format!(
            "static const llg_net_alias_part_t llg_net_alias_{index}__parts[] = {{ {parts} }};\n\
             static llg_net_alias_t llg_net_alias_{index} = {{ &{}, {visible}, {}, {}, llg_net_alias_{index}__parts, {} }};\n",
            sig.c_name,
            sig.ty.width(),
            sig.ty.signed() as u8,
            part_count,
        ));
    }
    render_net_views(model, out);
    render_module_paths(model, out);
    render_switch_network(model, out);
    render_timing_checks(model, out);
    render_sdf_annotations(model, out);
    // Named events use a stable waiter-table object plus an assignable handle.
    for ev in &model.events {
        if ev.is_array() {
            continue;
        }
        out.push_str(&format!(
            "static llg_event_object_t {}__object = {{ 0 }};\n\
             static llg_event_t {} = {{ &{}__object }};\n",
            ev.c_name, ev.c_name, ev.c_name,
        ));
    }
}

/// The select tables of each event array, with the identifier prefix of their
/// names.
pub(super) fn event_array_tables(model: &IrModel) -> Vec<(String, String)> {
    let mut tables = Vec::new();
    for ev in &model.events {
        let Some(dims) = ev.array_dims() else {
            continue;
        };
        let left = dims
            .iter()
            .map(|(left, _)| left.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let right = dims
            .iter()
            .map(|(_, right)| right.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let elements = ev
            .array_elements()
            .iter()
            .map(|index| format!("&{}", model.event(*index).c_name()))
            .collect::<Vec<_>>()
            .join(", ");
        tables.push((
            format!("{}__", ev.c_name()),
            format!(
                "static const int32_t {}__left[] = {{ {} }};\n\
                 static const int32_t {}__right[] = {{ {} }};\n\
                 static llg_event_t* const {}__elements[] = {{ {} }};\n",
                ev.c_name(),
                left,
                ev.c_name(),
                right,
                ev.c_name(),
                elements
            ),
        ));
    }
    tables
}

/// Persistent subprogram locals are model storage, not C lexical locals. A
/// declaration initializer is applied by the typed initialization operation;
/// this declaration only supplies the language default before that operation.
pub(super) fn render_static_local_decls(model: &IrModel, out: &mut String) {
    let mut emitted = std::collections::HashSet::new();
    for function in &model.funcs {
        for local in &function.locals {
            if !emitted.insert(local.c_name()) {
                continue;
            }
            if local.string {
                out.push_str(&format!("llg_string_t {} = {{0}};\n", local.c_name()));
                continue;
            }
            if local.real {
                out.push_str(&format!("double {} = 0.0;\n", local.c_name()));
                continue;
            }
            let init = "SV4_EMPTY";
            out.push_str(&format!("sv4_t {} = {init};\n", local.c_name()));
        }
    }
}

/// The model-wide row table of one-run net alias views
/// (`IrSignal::net_view_part`).
pub(in crate::sim::emit_c) const NET_VIEW_TABLE: &str = "llg_net_views";

/// One-run net alias views: zeroed descriptors, declared several per line,
/// and one `llg_net_view_t` row each in [`NET_VIEW_TABLE`], which
/// `llg_net_views_start` turns into bound views at start. Such a view costs
/// one name and one row instead of its own storage, part array, descriptor,
/// storage-table entries and start value. Nothing for a model without them.
fn render_net_views(model: &IrModel, out: &mut String) {
    let mut names = Vec::new();
    let mut rows = String::new();
    for (index, sig) in model.signals.iter().enumerate() {
        let Some((group, slot, group_bit)) = sig.net_view_part() else {
            continue;
        };
        rows.push_str(&format!(
            "    {{ &llg_net_alias_{index}, {{ &{}, {slot}, 0, {group_bit}, {} }}, {} }},\n",
            model.net_group(group).c_name,
            sig.ty.width(),
            u8::from(sig.ty.signed()),
        ));
        names.push(format!("llg_net_alias_{index}"));
    }
    if names.is_empty() {
        return;
    }
    for chunk in names.chunks(NET_DECLARATIONS_PER_LINE) {
        out.push_str(&format!("static llg_net_alias_t {};\n", chunk.join(", ")));
    }
    out.push_str(&format!(
        "static const llg_net_view_t {NET_VIEW_TABLE}[{}] = {{\n{rows}}};\n",
        names.len()
    ));
}

/// Storage address of a signal after alias resolution, as the runtime reads
/// module path sources.
pub(in crate::sim::emit_c) fn path_source_storage(model: &IrModel, index: usize) -> String {
    let mut index = index;
    let mut seen = IdSet::new();
    while seen.insert(index) {
        let Some(alias) = model.signals.get(index).and_then(|signal| signal.alias) else {
            break;
        };
        index = alias;
    }
    let signal = model.signal(index);
    if signal.net_alias.is_empty() {
        format!("&{}", signal.c_name)
    } else {
        format!("&llg_net_alias_{index}.visible")
    }
}

/// Bidirectional switch tables (`llg_switch_node_t`, `llg_switch_t` and the
/// direct controls `llg_switch_control_t`), after every net group they name;
/// nothing for a design without switches. The nodes of one connected network
/// are adjacent.
fn render_switch_network(model: &IrModel, out: &mut String) {
    let network = model.switch_network();
    if network.is_empty() {
        return;
    }
    out.push_str("static const llg_switch_node_t llg_switch_nodes[] = {\n");
    for node in network.nodes() {
        out.push_str(&format!(
            "    {{ &{}, {}u }},\n",
            model.net_group(node.group()).c_name,
            node.bit()
        ));
    }
    out.push_str("};\nstatic const llg_switch_t llg_switches[] = {\n");
    for switch in network.switches() {
        let mut flags = Vec::new();
        if switch.resistive() {
            flags.push("LLG_SWITCH_RESISTIVE");
        }
        if switch.controlled() {
            flags.push("LLG_SWITCH_CONTROLLED");
        }
        let flags = if flags.is_empty() {
            "0".to_owned()
        } else {
            flags.join(" | ")
        };
        out.push_str(&format!(
            "    {{ {}u, {}u, {flags} }},\n",
            switch.a(),
            switch.b()
        ));
    }
    out.push_str("};\n");
    if network.controls().is_empty() {
        return;
    }
    out.push_str("static const llg_switch_control_t llg_switch_controls[] = {\n");
    for control in network.controls() {
        out.push_str(&format!(
            "    {{ {}, {}u, {}u, {} }},\n",
            path_source_storage(model, control.signal()),
            control.bit(),
            control.switch(),
            u8::from(control.invert())
        ));
    }
    out.push_str("};\n");
}

/// First pool row of every destination of every module path set: rows are
/// numbered in set, destination and path order (`llg_path_row_pool`), as
/// `llg_module_paths_layout` consumes them.
pub(in crate::sim::emit_c) fn path_row_starts(model: &IrModel) -> Vec<Vec<usize>> {
    let mut next = 0;
    model
        .module_paths()
        .iter()
        .map(|set| {
            set.destinations()
                .iter()
                .map(|destination| {
                    let first = next;
                    next += destination.paths().len();
                    first
                })
                .collect()
        })
        .collect()
}

/// Module path set records and the writable pools their rows, destinations
/// and limits live in. The records are zero until `llg_module_paths_layout`
/// configures them at start from their templates
/// (`owned/model/initialization`); back-annotation addresses rows in
/// `llg_path_row_pool`.
fn render_module_paths(model: &IrModel, out: &mut String) {
    let sets = model.module_paths();
    if sets.is_empty() {
        return;
    }
    let names = (0..sets.len())
        .map(|index| format!("llg_path_set_{index}"))
        .collect::<Vec<_>>();
    for chunk in names.chunks(NET_DECLARATIONS_PER_LINE) {
        out.push_str(&format!(
            "static llg_module_path_set_t {};\n",
            chunk.join(", ")
        ));
    }
    let destinations = sets
        .iter()
        .map(|set| set.destinations().len())
        .sum::<usize>();
    let rows = sets
        .iter()
        .flat_map(|set| set.destinations())
        .map(|destination| destination.paths().len())
        .sum::<usize>();
    let limited = sets
        .iter()
        .flat_map(|set| set.destinations())
        .flat_map(|destination| destination.paths())
        .filter(|path| path.limits().is_some())
        .count();
    out.push_str(&format!(
        "static llg_module_path_dest_t llg_path_dest_pool[{}];\nstatic llg_module_path_t llg_path_row_pool[{}];\n",
        destinations.max(1),
        rows.max(1)
    ));
    if limited > 0 {
        out.push_str(&format!(
            "static uint64_t llg_path_limit_pool[{}];\n",
            2 * 12 * limited
        ));
    }
}

/// First pool check of every timing check set (`llg_timing_check_pool`), in
/// set order, as `llg_timing_checks_layout` consumes them.
pub(in crate::sim::emit_c) fn timing_check_starts(model: &IrModel) -> Vec<usize> {
    let mut next = 0;
    model
        .timing_checks()
        .iter()
        .map(|set| {
            let first = next;
            next += set.checks().len();
            first
        })
        .collect()
}

/// Timing check set records, the writable pools of their terminals, checks
/// and delayed-signal lines, and the pair tables of sets whose combined
/// checks SDF annotation resettles. The records are zero until
/// `llg_timing_checks_layout` configures them at start from their templates
/// (`owned/model/initialization`); back-annotation addresses checks in
/// `llg_timing_check_pool`. Nothing is emitted for a design without checks.
fn render_timing_checks(model: &IrModel, out: &mut String) {
    use crate::sim::emit_c::constants::c_string_literal;
    let sets = model.timing_checks();
    if sets.is_empty() {
        return;
    }
    let names = (0..sets.len())
        .map(|index| format!("llg_timing_set_{index}"))
        .collect::<Vec<_>>();
    for chunk in names.chunks(NET_DECLARATIONS_PER_LINE) {
        out.push_str(&format!(
            "static llg_timing_check_set_t {};\n",
            chunk.join(", ")
        ));
    }
    let count = |items: fn(&crate::sim::ir::IrTimingCheckSet) -> usize| {
        sets.iter().map(items).sum::<usize>()
    };
    for (element, name, total) in [
        (
            "llg_timing_terminal_t",
            "llg_timing_terminal_pool",
            count(|set| set.terminals().len()),
        ),
        (
            "llg_timing_check_t",
            "llg_timing_check_pool",
            count(|set| set.checks().len()),
        ),
        (
            "llg_timing_line_t",
            "llg_timing_line_pool",
            count(|set| set.lines().len()),
        ),
    ] {
        if total > 0 {
            out.push_str(&format!("static {element} {name}[{total}];\n"));
        }
    }
    // Pairs SDF annotation resettles (only in annotated designs).
    for (index, set) in sets.iter().enumerate() {
        if set.pairs().is_empty() {
            continue;
        }
        let row = |row: Option<u32>| row.map_or(-1, i64::from);
        let rows = set
            .pairs()
            .iter()
            .map(|pair| {
                format!(
                    "{{ .reference = {}u, .reference_edges = {}, .data = {}u, .data_edges = \
                     {}, .before = {}LL, .after = {}LL, .before_row = {}, .after_row = {}, \
                     .text = {}, .text_after = {}, .before_text = {}, .after_text = {} }}",
                    pair.reference,
                    pair.reference_edges,
                    pair.data,
                    pair.data_edges,
                    pair.before,
                    pair.after,
                    row(pair.before_row),
                    row(pair.after_row),
                    c_string_literal(&pair.text),
                    c_string_literal(&pair.text_after),
                    c_string_literal(&pair.before_text),
                    c_string_literal(&pair.after_text),
                )
            })
            .collect::<Vec<_>>();
        out.push_str(&format!(
            "static llg_timing_pair_t llg_timing_set_{index}__pairs[] = {{ {} }};\n",
            rows.join(", ")
        ));
    }
}

/// SDF annotation tables (IEEE 1800-2009 32): the writable delays of the
/// annotated gates, and per annotation its values and operations, each
/// pointing at the path row, timing check or gate delays it changes.
/// Nothing is emitted for a design without `$sdf_annotate` and `--sdf`.
fn render_sdf_annotations(model: &IrModel, out: &mut String) {
    use crate::sim::ir::IrSdfTarget;
    let row_starts = path_row_starts(model);
    let check_starts = timing_check_starts(model);
    // A row outside the pool (an unvalidated target) stays a C error.
    let row = |set: u32, destination: u32, path: u32| {
        row_starts
            .get(set as usize)
            .and_then(|set| set.get(destination as usize))
            .map_or(usize::MAX, |first| first + path as usize)
    };
    let gates = model.sdf_gate_delays();
    if !gates.is_empty() {
        let values = gates
            .iter()
            .map(|delay| {
                format!(
                    "{}ULL, {}ULL, {}ULL",
                    delay.rise, delay.fall, delay.turn_off
                )
            })
            .collect::<Vec<_>>();
        out.push_str(&format!(
            "static uint64_t llg_sdf_gate_delays[{}] = {{ {} }};\n",
            3 * gates.len(),
            values.join(", ")
        ));
    }
    // Each interconnect load keeps the delays of its sources; its path
    // takes their combination.
    for (index, load) in model.sdf_loads().iter().enumerate() {
        let name = format!("llg_sdf_load_{index}");
        out.push_str(&format!(
            "static uint64_t {name}__entries[{}];\nstatic uint8_t {name}__annotated[{}];\n\
             static llg_sdf_load_t {name} = {{ .path = &llg_path_row_pool[{}], \
             .entries = {name}__entries, .annotated = {name}__annotated, .n_entries = {}u }};\n",
            12 * load.entries,
            load.entries,
            row(load.set, load.destination, load.path),
            load.entries,
        ));
    }
    for (index, annotation) in model.sdf_annotations().iter().enumerate() {
        let name = format!("llg_sdf_annotation_{index}");
        let file = annotation
            .file
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() || "._/-".contains(ch) {
                    ch
                } else {
                    '_'
                }
            })
            .collect::<String>();
        out.push_str(&format!("/* SDF file {file} */\n"));
        let values = if annotation.values.is_empty() {
            "NULL".to_owned()
        } else {
            let values = annotation
                .values
                .iter()
                .map(|value| {
                    if *value == i64::MIN {
                        "(-9223372036854775807LL - 1)".to_owned()
                    } else {
                        format!("{value}LL")
                    }
                })
                .collect::<Vec<_>>();
            out.push_str(&format!(
                "static const int64_t {name}__values[] = {{ {} }};\n",
                values.join(", ")
            ));
            format!("{name}__values")
        };
        let ops = if annotation.ops.is_empty() {
            "NULL".to_owned()
        } else {
            let rows = annotation
                .ops
                .iter()
                .map(|op| {
                    let (kind, flags, target) = match op.target {
                        IrSdfTarget::Path {
                            set,
                            destination,
                            path,
                        } => (
                            "LLG_SDF_PATH",
                            0,
                            format!(
                                ".path = &llg_path_row_pool[{}]",
                                row(set, destination, path)
                            ),
                        ),
                        IrSdfTarget::Check { set, check, second } => (
                            "LLG_SDF_CHECK",
                            if second { 4 } else { 0 },
                            format!(
                                ".check = &llg_timing_check_pool[{}], .checks = \
                                 &llg_timing_set_{set}",
                                check_starts
                                    .get(set as usize)
                                    .map_or(usize::MAX, |first| first + check as usize)
                            ),
                        ),
                        IrSdfTarget::Pair { set, pair, after } => (
                            "LLG_SDF_PAIR",
                            if after { 4 } else { 0 },
                            format!(".index = {pair}u, .checks = &llg_timing_set_{set}"),
                        ),
                        IrSdfTarget::Load { load, entry } => (
                            "LLG_SDF_LOAD",
                            0,
                            format!(".index = {entry}u, .load = &llg_sdf_load_{load}"),
                        ),
                        IrSdfTarget::Gate { slot } => (
                            "LLG_SDF_GATE",
                            0,
                            format!(".gate = &llg_sdf_gate_delays[{}]", 3 * slot),
                        ),
                    };
                    format!(
                        "{{ .kind = {kind}, .flags = {}u, .delay = 0x{:x}u, .reject = 0x{:x}u, \
                         .error = 0x{:x}u, .derive = 0x{:x}u, .first = {}u, {target} }}",
                        op.flags | flags,
                        op.delay,
                        op.reject,
                        op.error,
                        op.derive,
                        op.first
                    )
                })
                .collect::<Vec<_>>();
            out.push_str(&format!(
                "static const llg_sdf_op_t {name}__ops[] = {{ {} }};\n",
                rows.join(",\n    ")
            ));
            format!("{name}__ops")
        };
        out.push_str(&format!(
            "static const llg_sdf_annotation_t {name} = {{ {ops}, {}u, {values} }};\n",
            annotation.ops.len()
        ));
    }
}

/// The generated condition evaluators of module path sets with
/// state-dependent paths (`llg_path_set_<n>__conditions`) and of timing check
/// sets with conditions (`llg_timing_set_<n>__conditions`), by name: `out[k]`
/// receives condition `k`, read in the instance's scope. They are rendered
/// before instance sharing, which replaces the evaluators of one cell
/// definition by one body reading its instance record through `context`.
pub(super) fn condition_evaluator_sources<'a, 'm>(
    ctx: &'a RCtx<'m>,
    names: &'a crate::sim::emit_c::owned::StorageNames<'m>,
) -> Result<BTreeMap<String, String>, String> {
    let paths = ctx
        .model
        .module_paths()
        .iter()
        .enumerate()
        .map(|(index, set)| {
            (
                format!("llg_path_set_{index}__conditions"),
                set.conditions(),
            )
        });
    let checks = ctx
        .model
        .timing_checks()
        .iter()
        .enumerate()
        .map(|(index, set)| {
            (
                format!("llg_timing_set_{index}__conditions"),
                set.conditions(),
            )
        });
    let mut sources = BTreeMap::new();
    for (c_name, conditions) in paths.chain(checks) {
        if conditions.is_empty() {
            continue;
        }
        let evaluator = crate::sim::ir::IrPreFn::MonEval {
            c_name: c_name.clone(),
            args: conditions.to_vec(),
            context: None,
            item: false,
            real_item: false,
        };
        let source = super::super::owned::model::pre_function(ctx, &evaluator, None, names)?;
        sources.insert(c_name, super::retained(source));
    }
    Ok(sources)
}
