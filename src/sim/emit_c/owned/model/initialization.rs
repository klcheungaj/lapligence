//! Dynamic startup replaces static packed constructors. Cleanup is idempotent.
use super::*;
use crate::sim::emit_c::constants::hoist_const_limbs;
use crate::sim::emit_c::destinations::assign;
use crate::sim::located::{locate_at, locate_at_origin};
use std::collections::{HashMap, HashSet};

mod instance_tables;

/// Value representation shared by every object in one storage table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum StorageKind {
    Packed {
        width: u32,
        signed: bool,
        two_state: bool,
    },
    Real,
}

/// Plain, statically allocated storage objects whose default and teardown
/// calls are emitted as one table-driven loop per value representation rather
/// than one call per object. A block flushes at the position its objects
/// previously occupied, so its ordering relative to the other initialization
/// and teardown statements is unchanged; objects inside a block are
/// independent, so their relative order does not matter.
#[derive(Default)]
struct StorageBlock {
    groups: Vec<(StorageKind, Vec<String>)>,
    index: HashMap<StorageKind, usize>,
}

impl StorageKind {
    /// The representation of a value of `width` bits; width 0 is `real`.
    fn of(width: u32, signed: bool, two_state: bool) -> Self {
        if width == 0 {
            StorageKind::Real
        } else {
            StorageKind::Packed {
                width,
                signed,
                two_state,
            }
        }
    }
}

impl StorageBlock {
    fn push(&mut self, name: &str, width: u32, signed: bool, two_state: bool) {
        let kind = StorageKind::of(width, signed, two_state);
        let groups = &mut self.groups;
        let slot = *self.index.entry(kind).or_insert_with(|| {
            groups.push((kind, Vec::new()));
            groups.len() - 1
        });
        self.groups[slot].1.push(name.to_owned());
    }

    fn flush(&mut self, tables: &mut StorageTables, init: &mut String, destroy: &mut String) {
        for (kind, names) in std::mem::take(&mut self.groups) {
            let default = match kind {
                StorageKind::Packed {
                    width,
                    signed,
                    two_state,
                } => super::super::super::constants::packed_default(width, signed, two_state),
                StorageKind::Real => String::new(),
            };
            if names.len() < 2 {
                for name in &names {
                    tables.span(&format!("&{name}"), &format!("sizeof({name})"));
                    match kind {
                        StorageKind::Packed { .. } => {
                            init.push_str(&format!(
                                "    {}\n",
                                assign(&format!("&{name}"), &default)
                            ));
                            destroy.push_str(&format!("    sv4_destroy(&{name});\n"));
                        }
                        StorageKind::Real => init.push_str(&format!("    {name} = 0.0;\n")),
                    }
                }
                continue;
            }
            let element = match kind {
                StorageKind::Packed { .. } => "sv4_t",
                StorageKind::Real => "double",
            };
            let table = tables.pointer_table(element, &names);
            tables.span_pointers(&table, element);
            let each = format!(
                "for (size_t _llg_n = 0; _llg_n < sizeof({table}) / sizeof({table}[0]); ++_llg_n)"
            );
            match kind {
                StorageKind::Packed { .. } => {
                    init.push_str(&format!(
                        "    {each}\n        {}\n",
                        assign(&format!("{table}[_llg_n]"), &default)
                    ));
                    destroy.push_str(&format!(
                        "    {each}\n        sv4_destroy({table}[_llg_n]);\n"
                    ));
                }
                StorageKind::Real => {
                    init.push_str(&format!("    {each}\n        *{table}[_llg_n] = 0.0;\n"));
                }
            }
        }
        self.index.clear();
    }
}

/// Consecutive fixed unpacked packed-storage arrays whose startup and teardown
/// run as one loop over a table of [`ARRAY_STORAGE_TYPE`] rows in model order:
/// a loop per array made the run-once storage functions the longest compile of
/// a large model. The order is kept although the arrays are independent: the
/// cells of an array with a contents marker are bound to it at start, and the
/// order of those runtime allocations lays out the binding index that writes
/// look up. A run of one keeps its own loop.
#[derive(Default)]
struct ArrayBlock {
    rows: Vec<ArrayRow>,
}

struct ArrayRow {
    name: String,
    total: u64,
    width: u32,
    signed: bool,
    two_state: bool,
    /// The array keeps its contents marker (`IrArray::contents_marker`).
    contents: bool,
}

impl ArrayRow {
    /// The [`fill_value`] digit of the cells' default.
    fn fill(&self) -> u8 {
        if self.two_state {
            0
        } else {
            2
        }
    }
}

/// `contents` is NULL for an array without a contents marker.
const ARRAY_STORAGE_TYPE: &str = "typedef struct { sv4_t* cells; sv4_t* contents; uint64_t total; uint32_t cell_width; uint8_t fill; int8_t cell_signed; } llg_array_storage_t;\n";

impl ArrayBlock {
    fn push(
        &mut self,
        name: &str,
        total: u64,
        width: u32,
        signed: bool,
        two_state: bool,
        contents: bool,
    ) {
        self.rows.push(ArrayRow {
            name: name.to_owned(),
            total,
            width,
            signed,
            two_state,
            contents,
        });
    }

    fn flush(&mut self, tables: &mut StorageTables, init: &mut String, destroy: &mut String) {
        let rows = std::mem::take(&mut self.rows);
        if rows.len() < 2 {
            for row in &rows {
                tables.array_span(&row.name, row.contents);
                array_loop(
                    init,
                    destroy,
                    &row.name,
                    row.total,
                    row.width,
                    row.signed,
                    row.two_state,
                    row.contents,
                    "",
                );
            }
            return;
        }
        let table = tables.array_table(&rows);
        let contents = if rows.iter().any(|row| row.contents) {
            format!(
                "\n        if ({table}[_llg_n].contents) llg_storage_span({table}[_llg_n].contents, sizeof(sv4_t));"
            )
        } else {
            String::new()
        };
        tables.spans.push_str(&format!(
            "    {}\n    {{\n        llg_storage_span({table}[_llg_n].cells, {table}[_llg_n].total * sizeof(sv4_t));{contents}\n    }}\n",
            table_loop(&table)
        ));
        let cell = |fill: u8| {
            assign(
                "&_llg_a->cells[_i]",
                &fill_value(fill, "_llg_a->cell_width", "_llg_a->cell_signed"),
            )
        };
        let default = if rows.iter().all(|row| row.fill() == rows[0].fill()) {
            cell(rows[0].fill())
        } else {
            format!(
                "if (_llg_a->fill == 0) {{\n                {}\n            }} else {{\n                {}\n            }}",
                cell(0),
                cell(2)
            )
        };
        // The contents lines only for a table with a marker, their test only
        // for one that mixes arrays with and without.
        let guard = if rows.iter().all(|row| row.contents) {
            ""
        } else {
            "if (_llg_a->contents) "
        };
        let (contents_init, bind, contents_destroy) = if rows.iter().any(|row| row.contents) {
            let marker = super::super::super::constants::packed_default(1, false, true);
            (
                format!(
                    "\n        {guard}{}",
                    assign("_llg_a->contents", &marker)
                ),
                format!("\n            {guard}llg_dependency_bind(&_llg_a->cells[_i], _llg_a->contents);"),
                format!("\n        {guard}sv4_destroy(_llg_a->contents);"),
            )
        } else {
            Default::default()
        };
        init.push_str(&format!(
            "    {} {{
        const llg_array_storage_t* _llg_a = &{table}[_llg_n];{contents_init}
        for (uint64_t _i = 0; _i < _llg_a->total; ++_i) {{
            {default}{bind}
        }}
    }}
",
            table_loop(&table),
        ));
        destroy.push_str(&format!(
            "    {} {{
        const llg_array_storage_t* _llg_a = &{table}[_llg_n];{contents_destroy}
        for (uint64_t _i = 0; _i < _llg_a->total; ++_i) {{
            sv4_destroy(&_llg_a->cells[_i]);
        }}
    }}
",
            table_loop(&table)
        ));
    }
}

/// Registers the dense arrays whose cells waits name one by one
/// (`IrArray::cell_waits`), in one table: the waiters of those cells wake
/// after the waiters of other storage, as through the per-cell markers they
/// once waited on. Descriptor arrays never had such markers.
fn late_cells(model: &IrModel, tables: &mut StorageTables, initialize: &mut String) {
    let rows = model
        .arrays
        .iter()
        .filter(|array| array.is_model_storage() && !array.sparse() && array.cell_waits)
        .map(|array| {
            format!(
                "    {{ {name}, {}ULL, (uint32_t)sizeof({name}[0]) }},\n",
                array.total,
                name = array.c_name
            )
        })
        .collect::<Vec<_>>();
    if rows.is_empty() {
        return;
    }
    tables.source.push_str(&format!(
        "static const llg_late_cells_t llg_late_cells[{}] = {{\n{}}};\n",
        rows.len(),
        rows.concat()
    ));
    initialize.push_str(&format!(
        "    llg_cells_settle_late(llg_late_cells, {});\n",
        rows.len()
    ));
}

/// `element_default` gives every cell (`{name}[_i]`) its fixed default after
/// the plain one; `contents` binds every cell to the array's contents marker.
#[allow(clippy::too_many_arguments)]
fn array_loop(
    init: &mut String,
    destroy: &mut String,
    name: &str,
    total: u64,
    width: u32,
    signed: bool,
    two_state: bool,
    contents: bool,
    element_default: &str,
) {
    let marker = super::super::super::model::contents_marker_name(name);
    if contents {
        defaults(init, destroy, &marker, 1, false, true);
    }
    init.push_str(&format!(
        "    for (uint64_t _i = 0; _i < {total}ULL; ++_i) {{\n"
    ));
    destroy.push_str(&format!(
        "    for (uint64_t _i = 0; _i < {total}ULL; ++_i) {{\n"
    ));
    defaults(
        init,
        destroy,
        &format!("{name}[_i]"),
        width,
        signed,
        two_state,
    );
    init.push_str(element_default);
    if contents {
        let bind = if width == 0 {
            "llg_dependency_bind_real"
        } else {
            "llg_dependency_bind"
        };
        init.push_str(&format!("    {bind}(&{name}[_i], &{marker});\n"));
    }
    init.push_str("    }\n");
    destroy.push_str("    }\n");
}

/// File-scope pointer tables referenced by the storage lifecycle loops.
#[derive(Default)]
struct StorageTables {
    source: String,
    /// The model's static storage extents (`llg_storage_span`), noted at
    /// the start of the storage defaults, before anything subscribes.
    spans: String,
    count: usize,
    constants: usize,
    array_type: bool,
    fill_type: bool,
}

impl StorageTables {
    /// Statement replacing `target` (a packed lvalue) with a fixed constant,
    /// whose multi-limb payload is read from a file-scope table rather than
    /// from compound literals in the startup function's frame.
    fn fixed_default(&mut self, target: &str, value: &IrConst) -> String {
        let name = format!("llg_default_{}", self.constants);
        self.constants += 1;
        let constructor = hoist_const_limbs(&emit_const(value), &name, &mut self.source);
        format!("    {}\n", assign(&format!("&{target}"), &constructor))
    }

    /// Notes `bytes` of static storage from `address`.
    fn span(&mut self, address: &str, bytes: &str) {
        self.spans
            .push_str(&format!("    llg_storage_span({address}, {bytes});\n"));
    }

    /// Notes the objects of type `element` that pointer table `table` lists.
    fn span_pointers(&mut self, table: &str, element: &str) {
        self.spans.push_str(&format!(
            "    llg_storage_span_pointers((const void* const*){table}, sizeof({table}) / sizeof({table}[0]), sizeof({element}));\n"
        ));
    }

    /// Notes the cells of model array `name` and its contents marker.
    fn array_span(&mut self, name: &str, contents: bool) {
        self.span(name, &format!("sizeof({name})"));
        if contents {
            let marker = super::super::super::model::contents_marker_name(name);
            self.span(&format!("&{marker}"), &format!("sizeof({marker})"));
        }
    }

    fn pointer_table(&mut self, element: &str, names: &[String]) -> String {
        let table = format!("llg_storage_{}", self.count);
        self.count += 1;
        self.named_pointer_table(element, &table, names);
        table
    }

    fn fill_table(&mut self, rows: &[FillRow]) -> String {
        if !self.fill_type {
            self.source.push_str(ARRAY_FILL_TYPE);
            self.fill_type = true;
        }
        let table = format!("llg_storage_{}", self.count);
        self.count += 1;
        self.source.push_str(&format!(
            "static const llg_array_fill_t {table}[{}] = {{\n",
            rows.len()
        ));
        for row in rows {
            self.source.push_str(&format!(
                "    {{ {}, {}ULL, {}u, {}u, {} }},\n",
                row.name,
                row.total,
                row.width,
                row.fill,
                u8::from(row.signed)
            ));
        }
        self.source.push_str("};\n");
        table
    }

    fn array_table(&mut self, rows: &[ArrayRow]) -> String {
        if !self.array_type {
            self.source.push_str(ARRAY_STORAGE_TYPE);
            self.array_type = true;
        }
        let table = format!("llg_storage_{}", self.count);
        self.count += 1;
        self.source.push_str(&format!(
            "static const llg_array_storage_t {table}[{}] = {{\n",
            rows.len()
        ));
        for row in rows {
            let name = &row.name;
            let contents = if row.contents {
                format!(
                    "&{}",
                    super::super::super::model::contents_marker_name(name)
                )
            } else {
                "NULL".to_owned()
            };
            self.source.push_str(&format!(
                "    {{ {name}, {contents}, {}ULL, {}u, {}u, {} }},\n",
                row.total,
                row.width,
                row.fill(),
                u8::from(row.signed)
            ));
        }
        self.source.push_str("};\n");
        table
    }

    fn named_pointer_table(&mut self, element: &str, table: &str, names: &[String]) {
        self.source.push_str(&format!(
            "static {element}* const {table}[{}] = {{\n",
            names.len()
        ));
        for chunk in names.chunks(8) {
            let entries = chunk
                .iter()
                .map(|name| format!("&{name}"))
                .collect::<Vec<_>>()
                .join(", ");
            self.source.push_str(&format!("    {entries},\n"));
        }
        self.source.push_str("};\n");
    }
}

fn table_loop(table: &str) -> String {
    format!("for (size_t _llg_n = 0; _llg_n < sizeof({table}) / sizeof({table}[0]); ++_llg_n)")
}

/// Interns equal `uint32_t`/`uint8_t` tables of the net shapes by content.
#[derive(Default)]
struct InternedTables {
    names: HashMap<String, String>,
}

impl InternedTables {
    fn name(&mut self, source: &mut String, prefix: &str, element: &str, values: String) -> String {
        let next = self.names.len();
        self.names
            .entry(format!("{element}:{values}"))
            .or_insert_with(|| {
                let name = format!("{prefix}_{next}");
                source.push_str(&format!(
                    "static const {element} {name}[] = {{ {values} }};\n"
                ));
                name
            })
            .clone()
    }
}

/// Net storage as data: every distinct net configuration is one
/// `llg_net_shape_t` row, every net one `{ net, shape }` row, and the
/// per-driver and per-bit arrays of all nets come from exact-size pools that
/// `llg_net_layout` slices at start. A net therefore costs a few table bytes
/// whatever its width, drivers or delays, instead of an initialized record
/// and five arrays.
fn net_storage_lifecycle(
    model: &IrModel,
    tables: &mut StorageTables,
    initialize: &mut String,
    destroy: &mut String,
) {
    let mut emitted = HashSet::new();
    let groups = model
        .net_groups
        .iter()
        .filter(|group| group.stored_cell.is_none() && emitted.insert(group.c_name.as_str()))
        .collect::<Vec<_>>();
    if groups.is_empty() {
        return;
    }
    // Module path destinations publish every bit through its own path-stage
    // record (one pool entry per bit).
    let path_destinations = model
        .module_paths()
        .iter()
        .flat_map(|set| set.destinations())
        .map(|destination| model.net_group(destination.group()).c_name.as_str())
        .collect::<HashSet<_>>();
    let join = |values: &mut dyn Iterator<Item = String>| values.collect::<Vec<_>>().join(", ");
    let mut interned = InternedTables::default();
    let mut shapes = HashMap::<String, usize>::new();
    let mut shape_rows = String::new();
    let mut net_rows = String::new();
    let mut views = Vec::new();
    let mut silent = String::new();
    let (mut drivers, mut path_bits, mut segments) = (0usize, 0usize, 0usize);
    for group in groups {
        // A delayed net with drivers shows X until its first delayed
        // transition (S2-D10); `net_delay_starts` then propagates it.
        // A plain group (`IrNetGroup::plain`) has no driver slot, and every
        // bit starts X until its one driver writes it (T0-D3).
        let n_drivers = if group.plain { 0 } else { group.n_drivers };
        let fill = match group.kind {
            _ if group.starts_unknown || group.plain => 2,
            IrNetKind::Tri0 | IrNetKind::Supply0 => 0,
            IrNetKind::Tri1 | IrNetKind::Supply1 => 1,
            _ => 3,
        };
        let path_destination = path_destinations.contains(group.c_name.as_str());
        let (propagation_enabled, rise, fall, turn_off) = match group.propagation_delay {
            Some(delay) => (1, delay.rise, delay.fall, delay.turn_off),
            None => (u8::from(path_destination), 0, 0, 0),
        };
        let (strength0, strength1) = if n_drivers == 0 {
            ("NULL".to_owned(), "NULL".to_owned())
        } else {
            let mut table = |values: &mut dyn Iterator<Item = String>| {
                interned.name(
                    &mut tables.source,
                    "llg_net_strength",
                    "uint8_t",
                    join(values),
                )
            };
            (
                table(
                    &mut group
                        .driver_strengths
                        .iter()
                        .map(|(zero, _)| zero.to_string()),
                ),
                table(
                    &mut group
                        .driver_strengths
                        .iter()
                        .map(|(_, one)| one.to_string()),
                ),
            )
        };
        // A delayed net driven in separate parts schedules each part on its
        // own (S2-D3); a net scheduled whole has no segments.
        let (n_segments, segment_lsb) =
            if group.propagation_delay.is_some() && !group.propagation_segments.is_empty() {
                let bounds = std::iter::once(0)
                    .chain(group.propagation_segments.iter().copied())
                    .chain(std::iter::once(group.width))
                    .map(|bound| format!("{bound}u"))
                    .collect::<Vec<_>>();
                let n = bounds.len() - 1;
                (
                    n,
                    interned.name(
                        &mut tables.source,
                        "llg_net_segments",
                        "uint32_t",
                        bounds.join(", "),
                    ),
                )
            } else {
                (0, "NULL".to_owned())
            };
        let (driven_runs, n_runs) = if group.driven_runs.is_empty() || group.plain {
            ("NULL".to_owned(), 0)
        } else {
            (
                interned.name(
                    &mut tables.source,
                    "llg_net_driven_runs",
                    "uint32_t",
                    join(
                        &mut group
                            .driven_runs
                            .iter()
                            .map(|(low, count)| format!("{low}u, {count}u")),
                    ),
                ),
                group.driven_runs.len(),
            )
        };
        let net_delayed = if group.runtime_delay {
            2
        } else {
            u8::from(group.propagation_delay.is_some())
        };
        let row = format!(
            "{{ {}u, {}, {}, {propagation_enabled}, {net_delayed}, {fill}, {}, {}, {strength0}, {strength1}, {rise}ULL, {fall}ULL, {turn_off}ULL, {n_segments}u, {segment_lsb}, {driven_runs}, {n_runs}u }}",
            group.width,
            u8::from(group.signed),
            group.kind.c_value(),
            u8::from(path_destination),
            n_drivers,
        );
        let next = shapes.len();
        let shape = *shapes.entry(row).or_insert_with_key(|row| {
            shape_rows.push_str(&format!("    {row},\n"));
            next
        });
        net_rows.push_str(&format!("    {{ &{}, {shape}u }},\n", group.c_name));
        drivers += n_drivers;
        if path_destination {
            path_bits += group.width as usize;
        }
        segments += n_segments;
        if group.silent_slots != 0 && !group.plain {
            silent.push_str(&format!(
                "    {{ &{}, {} }},\n",
                group.c_name, group.silent_slots
            ));
        }
        if let Some(view) = group
            .strength_view
            .and_then(|view| model.signals.get(view))
            .filter(|signal| !signal.omit)
        {
            views.push((group.c_name.as_str(), view.c_name.as_str()));
        }
    }
    tables.source.push_str(&format!(
        "static const llg_net_shape_t llg_net_shapes[{}] = {{\n{shape_rows}}};\n\
         static const struct {{ llg_net_t* net; uint32_t shape; }} llg_net_storage[] = {{\n{net_rows}}};\n",
        shapes.len()
    ));
    let mut pool = |element: &str, name: &str, count: usize| {
        if count == 0 {
            "NULL".to_owned()
        } else {
            tables
                .source
                .push_str(&format!("static {element} {name}[{count}];\n"));
            name.to_owned()
        }
    };
    let pools = [
        pool("sv4_t", "llg_net_cell_pool", drivers),
        pool("sv4_t*", "llg_net_driver_pool", drivers),
        pool("llg_net_driver_index_t", "llg_net_index_pool", drivers),
        pool("int32_t", "llg_net_overlap_pool", drivers),
        pool("llg_inertial_t*", "llg_net_path_bit_pool", path_bits),
        pool("llg_inertial_t*", "llg_net_segment_pool", segments),
    ];
    let each = table_loop("llg_net_storage");
    tables.spans.push_str(&format!(
        "    {each}\n        llg_storage_span(llg_net_storage[_llg_n].net, sizeof(llg_net_t));\n"
    ));
    initialize.push_str(&format!(
        "    {{\n        llg_net_pools_t pools = {{ {} }};\n        {each}\n            llg_net_layout(llg_net_storage[_llg_n].net, &llg_net_shapes[llg_net_storage[_llg_n].shape], &pools);\n    }}\n",
        pools.join(", ")
    ));
    for (net, view) in views {
        initialize.push_str(&format!("    {net}.strength = &{view};\n"));
    }
    // Silent member slots (`IrNetGroup::silent_slots`) are a table of their
    // own, so the shape rows of every other model stay as they were.
    if !silent.is_empty() {
        tables.source.push_str(&format!(
            "static const struct {{ llg_net_t* net; int32_t slots; }} llg_net_silent[] = {{\n{silent}}};\n"
        ));
        initialize.push_str(&format!(
            "    {}\n        llg_net_silent[_llg_n].net->silent_slots = llg_net_silent[_llg_n].slots;\n",
            table_loop("llg_net_silent")
        ));
    }
    initialize.push_str(&format!(
        "    {each} {{\n        llg_net_t* net = llg_net_storage[_llg_n].net;\n        for (int32_t slot = 0; slot < net->n_drivers; ++slot)\n            sv4_fill_to(net->drivers[slot], 3, net->width, net->is_signed);\n        llg_net_index_reset(net);\n        sv4_fill_to(&net->resolved, llg_net_shapes[llg_net_storage[_llg_n].shape].fill, net->width, net->is_signed);\n        net->n_aliases = 0;\n        llg_net_strength_reset(net);\n    }}\n"
    ));
    destroy.push_str(&format!(
        "    {each} {{\n        llg_net_t* net = llg_net_storage[_llg_n].net;\n        for (int32_t slot = 0; slot < net->n_drivers; ++slot)\n            sv4_destroy(net->drivers[slot]);\n        sv4_destroy(&net->resolved);\n        llg_net_start_release(net);\n        net->propagation = NULL;\n    }}\n"
    ));
    // Start the driven bits of every undelayed driven net at X until its
    // first driver write (decision T0-D3), in net order.
    if model
        .net_groups
        .iter()
        .any(|group| !group.driven_runs.is_empty() && !group.plain)
    {
        initialize.push_str(&format!(
            "    {each} {{\n        const llg_net_shape_t* shape = &llg_net_shapes[llg_net_storage[_llg_n].shape];\n        if (shape->driven_runs) llg_net_start_driven(llg_net_storage[_llg_n].net, shape->driven_runs, shape->n_driven_runs);\n    }}\n"
        ));
    }
}

/// Start every delayed or path-destination net that has drivers from X
/// through its delay, after aliases and module paths are bound. A
/// runtime-valued delay is unknown until its updater runs, so that updater
/// starts the propagation instead (`IrStmt::SetNetDelay`).
fn net_delay_starts(model: &IrModel, tables: &mut StorageTables, initialize: &mut String) {
    let mut emitted = HashSet::new();
    let mut started = Vec::new();
    for group in &model.net_groups {
        if !group.starts_unknown
            || group.stored_cell.is_some()
            || !emitted.insert(group.c_name.as_str())
        {
            continue;
        }
        if group.runtime_delay {
            initialize.push_str(&format!(
                "    llg_net_start_unknown(&{}, 0);\n",
                group.c_name
            ));
        } else {
            started.push(group.c_name.clone());
        }
    }
    if started.is_empty() {
        return;
    }
    let table = tables.pointer_table("llg_net_t", &started);
    initialize.push_str(&format!(
        "    {}\n        llg_net_start_unknown({table}[_llg_n], 1);\n",
        table_loop(&table)
    ));
}

fn alias_visible_lifecycle(table: &str, initialize: &mut String, destroy: &mut String) {
    let each = table_loop(table);
    initialize.push_str(&format!(
        "    {each} {{\n        llg_net_alias_t* alias = {table}[_llg_n];\n        sv4_copy(&alias->visible, alias->storage);\n    }}\n"
    ));
    destroy.push_str(&format!(
        "    {each}\n        sv4_destroy(&{table}[_llg_n]->visible);\n"
    ));
}

pub(in crate::sim::emit_c) fn storage_lifecycle(
    ctx: &RCtx<'_>,
    dispatch: &VirtualDispatch,
    evaluators: &HashMap<String, (String, String)>,
    out: &mut String,
) -> Result<(), String> {
    let model = ctx.model;
    let mut initialize = String::from("    llg_model_constants_init();\n");
    let mut destroy = String::new();
    let mut tables = StorageTables::default();
    let mut block = StorageBlock::default();
    let mut fixed_defaults = String::new();
    let mut emitted = HashSet::new();
    let cell_stored = model.cell_stored_signals();
    for (index, signal) in model.signals.iter().enumerate() {
        if signal.net_driver.is_some()
            || signal.alias.is_some()
            || (signal.omit && signal.net_alias.is_empty())
            || signal.net_view_part().is_some()
            || cell_stored[index]
            || !emitted.insert(signal.c_name.clone())
        {
            continue;
        }
        block.push(
            &signal.c_name,
            signal.ty.width(),
            signal.ty.signed(),
            signal.ty.two_state(),
        );
        if let Some(value) = &signal.fixed_default {
            fixed_defaults.push_str(&tables.fixed_default(&signal.c_name, value));
        }
    }
    block.flush(&mut tables, &mut initialize, &mut destroy);
    initialize.push_str(&std::mem::take(&mut fixed_defaults));
    net_storage_lifecycle(model, &mut tables, &mut initialize, &mut destroy);
    if model
        .signals
        .iter()
        .any(|signal| signal.net_view_part().is_some())
    {
        // One-run views start before the other aliases bind, after every
        // net is laid out and started.
        let table = super::super::super::model::storage::NET_VIEW_TABLE;
        let count = format!("sizeof({table}) / sizeof({table}[0])");
        initialize.push_str(&format!("    llg_net_views_start({table}, {count});\n"));
        destroy.push_str(&format!("    llg_net_views_release({table}, {count});\n"));
    }
    let aliases = model
        .signals
        .iter()
        .enumerate()
        .filter(|(_, signal)| !signal.net_alias.is_empty() && signal.net_view_part().is_none())
        .map(|(index, _)| format!("llg_net_alias_{index}"))
        .collect::<Vec<_>>();
    if !aliases.is_empty() {
        let table = tables.pointer_table("llg_net_alias_t", &aliases);
        tables.span_pointers(&table, "llg_net_alias_t");
        alias_visible_lifecycle(&table, &mut initialize, &mut destroy);
        // All visible owners exist before bindings refresh any of them.
        initialize.push_str(&format!(
            "    {}\n        llg_net_alias_bind({table}[_llg_n]);\n",
            table_loop(&table)
        ));
    }
    if model
        .net_groups
        .iter()
        .any(|group| group.stored_cell.is_none())
    {
        destroy.push_str(&format!(
            "    {}\n        llg_net_alias_clear(llg_net_storage[_llg_n].net);\n",
            table_loop("llg_net_storage")
        ));
    }
    instance_tables::module_path_tables(model, evaluators, &mut tables, &mut initialize);
    instance_tables::timing_check_tables(model, evaluators, &mut tables, &mut initialize);
    // Module path sets take the initialized source values as their change
    // reference; the runtime releases their state at cleanup. Global pulse
    // controls that differ from the defaults are set first.
    let pulse = model.path_pulse();
    if !model.module_paths().is_empty() && pulse != crate::sim::ir::IrPathPulseOptions::default() {
        let tristate = |value: Option<bool>| match value {
            None => -1,
            Some(value) => i32::from(value),
        };
        initialize.push_str(&format!(
            "    llg_module_paths_configure({}u, {}u, {}, {});\n",
            pulse.reject_percent,
            pulse.error_percent,
            tristate(
                pulse
                    .style
                    .map(|style| style == crate::sim::ir::IrPulseStyle::OnDetect)
            ),
            tristate(pulse.show_cancelled),
        ));
    }
    // Startup annotations (`--sdf` files and calls that lead an initial
    // procedure) write the delay and limit tables before the path sets, the
    // delayed nets and the timing checks start, so their first transitions
    // already use the annotated values.
    for index in model.sdf_startup() {
        initialize.push_str(&format!(
            "    llg_sdf_apply(&llg_sdf_annotation_{index});\n"
        ));
    }
    if !model.module_paths().is_empty() {
        initialize.push_str(&format!(
            "    {}\n        llg_module_paths_start(llg_path_sets[_llg_n].set);\n",
            table_loop("llg_path_sets")
        ));
    }
    net_delay_starts(model, &mut tables, &mut initialize);
    // Switch networks bind their member nets once every net, alias, path and
    // net delay is set up, and solve each network once.
    let network = model.switch_network();
    if !network.is_empty() {
        initialize.push_str(&format!(
            "    llg_switches_start(llg_switch_nodes, {}u, llg_switches, {}u);\n",
            network.nodes().len(),
            network.switches().len()
        ));
        if !network.controls().is_empty() {
            initialize.push_str(&format!(
                "    llg_switch_controls_start(llg_switch_controls, {}u);\n",
                network.controls().len()
            ));
        }
    }
    // Timing check sets take the initialized terminal values as their change
    // reference and start their delayed signals once the nets are set up;
    // reporting is on unless turned off.
    if !model.timing_checks().is_empty() && !model.timing_check_options().messages {
        initialize.push_str("    llg_timing_checks_configure(0);\n");
    }
    if let Some(doorbell) = model.timing_doorbell() {
        initialize.push_str(&format!(
            "    llg_timing_checks_doorbell(&{});\n",
            model.signal(doorbell).c_name
        ));
    }
    if !model.timing_checks().is_empty() {
        initialize.push_str(&format!(
            "    {}\n        llg_timing_checks_start(llg_timing_sets[_llg_n].set);\n",
            table_loop("llg_timing_sets")
        ));
    }
    emitted.clear();
    // Function return slots and static locals are independent persistent
    // objects: tabled packed/real defaults first, then string/chandle resets
    // and explicit fixed defaults in their original order.
    let mut native_init = String::new();
    let mut native_destroy = String::new();
    for (index, function) in model.funcs.iter().enumerate() {
        if !function.automatic {
            if function.ret_string {
                string_defaults(
                    &mut native_init,
                    &mut native_destroy,
                    &format!("_llg_native_ret_{index}"),
                );
            } else if function.ret_chandle {
                native_init.push_str(&format!("    _llg_native_ret_{index} = NULL;\n"));
            }
            if let Some(ty) = function.ret.filter(|_| function.return_signal.is_none()) {
                block.push(
                    &format!("_llg_ret_{index}"),
                    ty.width(),
                    ty.signed(),
                    ty.two_state(),
                );
                if let Some(value) = &function.return_default {
                    fixed_defaults
                        .push_str(&tables.fixed_default(&format!("_llg_ret_{index}"), value));
                }
            }
        }
        for local in &function.locals {
            if emitted.insert(local.c_name().to_owned()) {
                if local.string {
                    string_defaults(&mut native_init, &mut native_destroy, local.c_name());
                } else {
                    block.push(
                        local.c_name(),
                        if local.real { 0 } else { local.width() },
                        local.signed(),
                        local.two_state,
                    );
                    if let Some(value) = &local.fixed_default {
                        fixed_defaults.push_str(&tables.fixed_default(local.c_name(), value));
                    }
                }
            }
        }
    }
    block.flush(&mut tables, &mut initialize, &mut destroy);
    initialize.push_str(&native_init);
    initialize.push_str(&std::mem::take(&mut fixed_defaults));
    destroy.push_str(&native_destroy);
    initialize.push_str(&super::super::native_values::native_type_tables(model)?.1);
    initialize.push_str(&super::super::patterns::pattern_setup(model));
    destroy.push_str(&super::super::native_values::native_value_teardown(model));
    let mut arrays = ArrayBlock::default();
    for array in model.arrays.iter().filter(|array| array.is_model_storage()) {
        let width = if array.real { 0 } else { array.elem_width };
        // `real` arrays keep their own loop over `double` cells; so do arrays
        // with a fixed element default, which differs per array.
        if !array.sparse() {
            match &array.element_default {
                None if !array.real => arrays.push(
                    &array.c_name,
                    array.total,
                    width,
                    array.signed,
                    array.two_state,
                    array.contents_marker,
                ),
                default => {
                    arrays.flush(&mut tables, &mut initialize, &mut destroy);
                    let element_default = default.as_ref().map_or_else(String::new, |value| {
                        tables.fixed_default(&format!("{}[_i]", array.c_name), value)
                    });
                    tables.array_span(&array.c_name, array.contents_marker);
                    array_loop(
                        &mut initialize,
                        &mut destroy,
                        &array.c_name,
                        array.total,
                        width,
                        array.signed,
                        array.two_state,
                        array.contents_marker,
                        &element_default,
                    );
                }
            }
            continue;
        }
        arrays.flush(&mut tables, &mut initialize, &mut destroy);
        let contents = if array.contents_marker {
            let marker = super::super::super::model::contents_marker_name(&array.c_name);
            defaults(&mut initialize, &mut destroy, &marker, 1, false, true);
            format!("&{marker}")
        } else {
            "NULL".to_owned()
        };
        let value = array
            .element_default
            .as_ref()
            .map(emit_const)
            .unwrap_or_else(|| {
                super::super::super::constants::packed_default(
                    array.elem_width,
                    array.signed,
                    array.two_state,
                )
            });
        initialize.push_str(&format!(
            "    llg_fixed_array_init(&{}, {}ULL, {value}, {contents});\n",
            array.c_name, array.total
        ));
        if let Some(cells) = super::super::super::constants::fixed_array_initial_cells(
            array,
            &format!("&{}", array.c_name),
        ) {
            initialize.push_str(&format!("    {cells}\n"));
        }
        destroy.push_str(&format!(
            "    llg_fixed_array_destroy(&{});\n",
            array.c_name
        ));
    }
    arrays.flush(&mut tables, &mut initialize, &mut destroy);
    late_cells(model, &mut tables, &mut initialize);
    if model
        .arrays
        .iter()
        .any(|array| !array.net_elements.is_empty())
    {
        // The cell table of `render_array_net_cells`: in array order, each
        // view is described, copied and bound before the next.
        let each = table_loop("llg_array_net_cells");
        tables.span("llg_array_nets", "sizeof(llg_array_nets)");
        initialize.push_str(&format!(
            "    {each} {{\n        const llg_array_net_cell_t* row = &llg_array_net_cells[_llg_n];\n        llg_net_alias_t* alias = &llg_array_nets[_llg_n];\n        alias->storage = row->cell;\n        alias->width = row->width;\n        alias->is_signed = row->is_signed;\n        alias->parts = &llg_array_net_parts[row->first_part];\n        alias->n_parts = row->n_parts;\n        alias->publication_target = row->cell;\n        sv4_copy(&alias->visible, alias->storage);\n        llg_net_alias_bind(alias);\n    }}\n"
        ));
        destroy.push_str(&format!(
            "    {each}\n        sv4_destroy(&llg_array_nets[_llg_n].visible);\n"
        ));
    }
    // The runtime unlinks held shadows at cleanup, before this releases them.
    let shadows = super::super::super::model::nba_shadow_storage(model)
        .into_iter()
        .map(super::super::super::model::nba_shadow_name)
        .collect::<Vec<_>>();
    if !shadows.is_empty() {
        let table = "llg_nba_shadows";
        tables.named_pointer_table("llg_nba_shadow_t", table, &shadows);
        destroy.push_str(&format!(
            "    {}\n        llg_nba_shadow_destroy({table}[_llg_n]);\n",
            table_loop(table)
        ));
    }
    // So are the tables of shadows of array cells, each by its cell count.
    let element_shadows = super::super::super::model::nba_element_shadow_tables(model);
    if !element_shadows.is_empty() {
        let table = "llg_nba_element_shadows";
        let first = element_shadows
            .iter()
            .map(|(name, _)| format!("{name}[0]"))
            .collect::<Vec<_>>();
        tables.named_pointer_table("llg_nba_shadow_t", table, &first);
        let cells = element_shadows
            .iter()
            .map(|(_, cells)| cells.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        tables.source.push_str(&format!(
            "static const uint16_t llg_nba_element_shadow_cells[{}] = {{ {cells} }};\n",
            element_shadows.len()
        ));
        destroy.push_str(&format!(
            "    {}\n        llg_nba_shadows_destroy({table}[_llg_n], llg_nba_element_shadow_cells[_llg_n]);\n",
            table_loop(table)
        ));
    }
    for container in model
        .containers
        .iter()
        .filter(|container| container.is_global_storage())
    {
        let name = &container.c_name;
        defaults(
            &mut initialize,
            &mut destroy,
            &format!("{name}_llg_contents_dep"),
            1,
            false,
            true,
        );
        defaults(
            &mut initialize,
            &mut destroy,
            &format!("{name}_llg_shape_dep"),
            1,
            false,
            true,
        );
        initialize.push_str(&super::super::super::containers::declaration_and_init(container)?.1);
        destroy.push_str(&super::super::super::containers::destroy(container));
        if let Some(start) = super::super::super::containers::fixed_view_start(container, name) {
            initialize.push_str(&format!("    {start}\n"));
        }
    }
    for object in &model.objects {
        let name = &object.c_name;
        match object.ty {
            IrObjectType::String => {
                string_defaults(&mut initialize, &mut destroy, name);
                defaults(
                    &mut initialize,
                    &mut destroy,
                    &format!("{name}_llg_dep"),
                    1,
                    false,
                    true,
                );
                initialize.push_str(&format!("    {name}.notify = llg_dependency_changed; {name}.dependency = &{name}_llg_dep;\n"));
            }
            IrObjectType::Chandle => {
                initialize.push_str(&format!("    {name} = NULL;\n"));
                defaults(
                    &mut initialize,
                    &mut destroy,
                    &format!("{name}_llg_dep"),
                    1,
                    false,
                    true,
                );
            }
            IrObjectType::Process => {
                initialize.push_str(&format!("    {name} = NULL;\n"));
                destroy.push_str(&format!("    llg_process_assign(&{name}, NULL);\n"));
                defaults(
                    &mut initialize,
                    &mut destroy,
                    &format!("{name}_llg_dep"),
                    1,
                    false,
                    true,
                );
            }
            IrObjectType::Semaphore => initialize.push_str(&format!("    {name} = NULL;\n")),
        }
    }
    for event in model.events.iter().filter(|event| !event.is_array()) {
        initialize.push_str(&format!(
            "    llg_event_object_reset(&{name}__object);\n    {name}.object = &{name}__object;\n",
            name = event.c_name
        ));
        destroy.push_str(&format!(
            "    llg_event_object_reset(&{name}__object);\n",
            name = event.c_name
        ));
    }
    if !model.classes.is_empty() {
        destroy.push_str("    llg_class_storage_destroy();\n");
    }
    // The extents first: nothing subscribes before them.
    let spans = std::mem::take(&mut tables.spans);
    let storage = format!("static void llg_model_storage_defaults(void) {{\n{spans}{initialize}}}\n\nstatic void llg_model_storage_destroy(void) {{\n{destroy}    llg_model_constants_destroy();\n}}\n\n");
    let mut frame = Frame::new(ctx);
    frame.static_initialization = true;
    // SV static initialization may call legal zero-time user functions. The
    // runtime is already initialized and the frame is not a coroutine:
    // functions cannot contain timing, and lowering rejects a static
    // initializer whose calls reach a fork or nonblocking assignment (SV
    // 13.4.4). The recursion-depth guard still bounds any user call.
    // Temporaries live in a block that closes before `_llg_return`, so a
    // jump there never skips an initialization.
    frame.line("{");
    // A failing step is located at its declaration: an initializer's own
    // origin, or the variable whose static initialization scope holds it.
    let mut scope_location = None;
    let mut fills = FillRun::default();
    for step in &model.init_steps {
        if let Some(row) = fill_row(model, step) {
            fills.push(step, row);
            continue;
        }
        fills.flush(&mut frame, dispatch, &mut tables)?;
        match step {
            IrInitStep::StaticScopeEnter { location, .. } => scope_location = Some(location),
            IrInitStep::StaticScopeLeave => scope_location = None,
            _ => {}
        }
        initialization_step(&mut frame, dispatch, step).map_err(|error| {
            match (step, scope_location) {
                (IrInitStep::Initialize(initialization), _) => {
                    locate_at_origin(initialization.origin(), error)
                }
                (_, Some(location)) => locate_at(location, error),
                (_, None) => error,
            }
        })?;
    }
    fills.flush(&mut frame, dispatch, &mut tables)?;
    for object in &model.objects {
        if let Some(initial) = &object.initial {
            frame.string_assign(&format!("&{}", object.c_name), initial)?;
        }
    }
    frame.line("}");
    // A `$finish`, a `$fatal` or a run-ending error inside an initializer (a
    // null handle read, for example) leaves the frame like a plain function,
    // and no later initializer runs; the model then ends the run through
    // its normal end-of-run path without starting any process.
    frame.line("if (0) goto _llg_return;");
    frame.line("_llg_return: ;");
    // An initializer left early never reached its scope ends; final
    // procedures must not run inside them.
    if model
        .init_steps
        .iter()
        .any(|step| matches!(step, IrInitStep::StaticScopeEnter { .. }))
    {
        frame.line("llg_rt_static_init_leave();");
    }
    if model.init_steps.iter().any(|step| match step {
        IrInitStep::Execute { random_scope, .. } => random_scope.is_some(),
        IrInitStep::Initialize(initialization) => initialization.random_scope().is_some(),
        _ => false,
    }) {
        frame.line("llg_rng_initializer_scope_end();");
    }
    frame.end_frame_scopes();
    out.push_str(&tables.source);
    out.push_str(&storage);
    out.push_str(&format!(
        "static void llg_model_initializers(void) {{\n{}{}\n}}\n\n",
        frame.prologue(),
        frame.body()
    ));
    Ok(())
}

fn string_defaults(init: &mut String, destroy: &mut String, name: &str) {
    init.push_str(&format!("    {name} = (llg_string_t){{0}};\n"));
    destroy.push_str(&format!(
        "    llg_string_destroy(&{name}); {name} = (llg_string_t){{0}};\n"
    ));
}

fn defaults(
    init: &mut String,
    destroy: &mut String,
    name: &str,
    width: u32,
    signed: bool,
    two_state: bool,
) {
    if width == 0 {
        init.push_str(&format!("    {name} = 0.0;\n"));
    } else {
        init.push_str(&format!(
            "    {}\n",
            assign(
                &format!("&{name}"),
                &super::super::super::constants::packed_default(width, signed, two_state)
            )
        ));
        destroy.push_str(&format!("    sv4_destroy(&{name});\n"));
    }
}

fn set_initial(frame: &mut Frame<'_, '_>, target: Binding, value: Value) {
    let value = frame.convert(
        value,
        target.width,
        target.signed,
        target.two_state,
        target.shortreal,
    );
    if target.width == 0 {
        frame.line(format!("*({}) = {};", target.address, value.code));
    } else {
        frame.line(format!("sv4_move({}, &{});", target.address, value.code));
    }
    frame.discard(value);
}

/// Consecutive `FillArrayX`/`FillArrayZ` steps of plain packed arrays as one
/// loop over a table of [`ARRAY_FILL_TYPE`] rows in step order: a loop each
/// made `llg_model_initializers` a long compile. A run of one keeps its loop.
#[derive(Default)]
struct FillRun<'m> {
    steps: Vec<&'m IrInitStep>,
    rows: Vec<FillRow>,
}

/// `fill` is the `sv4_fill` digit: 0 two-state zero, 2 X, 3 Z.
struct FillRow {
    name: String,
    total: u64,
    width: u32,
    signed: bool,
    fill: u8,
}

const ARRAY_FILL_TYPE: &str = "typedef struct { sv4_t* cells; uint64_t total; uint32_t cell_width; uint8_t fill; int8_t cell_signed; } llg_array_fill_t;\n";

fn fill_value(fill: u8, width: &str, signed: &str) -> String {
    match fill {
        0 => format!("sv4_from_u64(0, {width}, {signed})"),
        2 => format!("sv4_x({width}, {signed})"),
        _ => format!("sv4_fill(3, {width}, {signed})"),
    }
}

/// The row of a fill step whose array has nothing but its cells to fill;
/// `None` keeps the step's own loop.
fn fill_row(model: &IrModel, step: &IrInitStep) -> Option<FillRow> {
    let (IrInitStep::FillArrayX(index) | IrInitStep::FillArrayZ(index)) = step else {
        return None;
    };
    let array = model.array(*index);
    let z = matches!(step, IrInitStep::FillArrayZ(_));
    if array.real
        || array.sparse()
        || !array.net_elements.is_empty()
        || array.net.iter().any(|net| !net.constant_cells.is_empty())
        || (!z && array.element_default.is_some())
    {
        return None;
    }
    let fill = if z {
        3
    } else if array.two_state {
        0
    } else {
        2
    };
    Some(FillRow {
        name: array.c_name.clone(),
        total: array.total,
        width: array.elem_width,
        signed: array.signed,
        fill,
    })
}

impl<'m> FillRun<'m> {
    fn push(&mut self, step: &'m IrInitStep, row: FillRow) {
        self.steps.push(step);
        self.rows.push(row);
    }

    fn flush(
        &mut self,
        frame: &mut Frame<'_, '_>,
        dispatch: &VirtualDispatch,
        tables: &mut StorageTables,
    ) -> Result<(), String> {
        let rows = std::mem::take(&mut self.rows);
        let steps = std::mem::take(&mut self.steps);
        if rows.len() < 2 {
            for step in steps {
                initialization_step(frame, dispatch, step)?;
            }
            return Ok(());
        }
        let table = tables.fill_table(&rows);
        frame.line(format!("{} {{", table_loop(&table)));
        frame.line(format!(
            "const llg_array_fill_t* _llg_f = &{table}[_llg_n];"
        ));
        frame.line("for (uint64_t _i = 0; _i < _llg_f->total; ++_i) {");
        let mut fills = rows.iter().map(|row| row.fill).collect::<Vec<_>>();
        fills.sort_unstable();
        fills.dedup();
        let assign_fill = |frame: &mut Frame<'_, '_>, fill: u8| {
            frame.assign(
                "&_llg_f->cells[_i]",
                &fill_value(fill, "_llg_f->cell_width", "_llg_f->cell_signed"),
            );
        };
        if let [fill] = fills.as_slice() {
            assign_fill(frame, *fill);
        } else {
            frame.line("switch (_llg_f->fill) {");
            for (position, fill) in fills.iter().enumerate() {
                if position + 1 == fills.len() {
                    frame.line("default:");
                } else {
                    frame.line(format!("case {fill}:"));
                }
                assign_fill(frame, *fill);
                frame.line("break;");
            }
            frame.line("}");
        }
        frame.line("}");
        frame.line("}");
        Ok(())
    }
}

fn initialization_step(
    frame: &mut Frame<'_, '_>,
    dispatch: &VirtualDispatch,
    step: &IrInitStep,
) -> Result<(), String> {
    let model = frame.ctx.model;
    match step {
        IrInitStep::FillArrayX(index) | IrInitStep::FillArrayZ(index) => {
            let array = model.array(*index);
            if array.real && matches!(step, IrInitStep::FillArrayZ(_)) {
                return Err("real arrays cannot be initialized to Z".to_owned());
            }
            let value = if array.real {
                "0.0".to_owned()
            } else if matches!(step, IrInitStep::FillArrayZ(_)) {
                format!(
                    "sv4_fill(3, {}, {})",
                    array.elem_width,
                    u8::from(array.signed)
                )
            } else if let Some(value) = &array.element_default {
                emit_const(value)
            } else {
                super::super::super::constants::packed_default(
                    array.elem_width,
                    array.signed,
                    array.two_state,
                )
            };
            if array.sparse() {
                frame.line(format!(
                    "llg_fixed_array_reset(&{}, {value});",
                    array.c_name
                ));
                return Ok(());
            }
            frame.line(format!(
                "for (uint64_t _i = 0; _i < {}ULL; ++_i) {{",
                array.total
            ));
            if array.real {
                frame.line(format!("{}[_i] = {value};", array.c_name));
            } else {
                frame.assign(&format!("&{}[_i]", array.c_name), &value);
            }
            frame.line("}");
            // Undriven pull/supply cells hold their constant net value; Z
            // runs are already filled above.
            for run in array.net.iter().flat_map(|net| &net.constant_cells) {
                let fill = run.kind.undriven_fill();
                if fill == 3 {
                    continue;
                }
                frame.line(format!(
                    "for (uint64_t _i = {}ULL; _i < {}ULL; ++_i) {{",
                    run.first,
                    run.first + run.count
                ));
                frame.assign(
                    &format!("&{}[_i]", array.c_name),
                    &format!(
                        "sv4_fill({fill}, {}, {})",
                        array.elem_width,
                        u8::from(array.signed)
                    ),
                );
                frame.line("}");
            }
            // A cell that stores a plain group's value starts X, as the
            // group's driven bits do (decision T0-D3).
            for (first, count) in stored_cell_runs(array) {
                frame.line(format!(
                    "for (uint64_t _i = {first}ULL; _i < {}ULL; ++_i) {{",
                    first + count
                ));
                frame.assign(
                    &format!("&{}[_i]", array.c_name),
                    &format!(
                        "sv4_fill(2, {}, {})",
                        array.elem_width,
                        u8::from(array.signed)
                    ),
                );
                frame.line("}");
            }
            if !array.net_elements.is_empty() {
                let offset = model.arrays[..*index]
                    .iter()
                    .map(|array| array.net_elements.len())
                    .sum::<usize>();
                let end = offset + array.net_elements.len();
                frame.line(format!(
                    "for (size_t _llg_n = {offset}; _llg_n < {end}; ++_llg_n) {{"
                ));
                frame.line("llg_net_alias_t* alias = &llg_array_nets[_llg_n];");
                frame.line("sv4_replace(alias->storage, llg_net_alias_read(alias));");
                frame.line("}");
            }
        }
        IrInitStep::SetScalar { sig, value } => {
            let signal = model.signal(*sig);
            if signal.net_view_part().is_some() {
                // A one-run view has no storage: its value is its group's
                // bits from `llg_net_views_start` on, as a storage start
                // value written after the bind never reached it either.
                return Ok(());
            }
            let target = Binding {
                address: format!("&{}", signal.c_name),
                width: signal.ty.width(),
                signed: signal.ty.signed(),
                two_state: signal.ty.two_state(),
                shortreal: matches!(signal.ty, IrType::Real { shortreal: true }),
                automatic: false,
            };
            let mut result = frame.constant(value, false);
            result.fill = value.fill;
            set_initial(frame, target, result);
        }
        IrInitStep::SetArrayElem { arr, index, value } => {
            let array = model.array(*arr);
            let target = Binding {
                address: array.cell_address(&index.to_string()),
                width: if array.real { 0 } else { array.elem_width },
                signed: array.signed,
                two_state: array.two_state,
                shortreal: array.shortreal,
                automatic: false,
            };
            let mut result = frame.constant(value, false);
            result.fill = value.fill;
            set_initial(frame, target, result);
        }
        IrInitStep::RegisterSampled(index) => {
            let signal = model.signal(*index);
            if matches!(signal.ty, IrType::Real { .. }) {
                frame.line(format!("llg_sampled_register_real(&{});", signal.c_name));
                return Ok(());
            }
            frame.line(format!(
                "llg_sampled_register({});",
                frame.canonical_signal(*index)
            ));
        }
        IrInitStep::RegisterSampledHistory { sig, ticks } => {
            frame.line(format!(
                "llg_sampled_register_history({}, {ticks}ULL);",
                frame.canonical_signal(*sig)
            ));
        }
        IrInitStep::StaticScopeEnter { variable, location } => {
            frame.line(format!(
                "llg_rt_static_init_enter({}, {});",
                super::super::super::constants::c_string_literal(variable),
                super::super::super::constants::c_string_literal(location)
            ));
        }
        IrInitStep::StaticScopeLeave => frame.line("llg_rt_static_init_leave();"),
        IrInitStep::WriteNet { group, slot, value } => {
            let net = model.net_group(*group);
            if let Some((lsb, part)) = narrow_driven_run(value, net.width) {
                // A narrow delayed driver of a wider shared group starts on its
                // own bits: no group-wide constant per driver.
                let part = frame.constant(&part, false);
                frame.line(format!(
                    "llg_net_write_driven_part(&{}, {slot}, {}, {lsb}u);",
                    net.c_name, part.code
                ));
                frame.discard(part);
                return Ok(());
            }
            let mut result = frame.constant(value, false);
            result.fill = value.fill;
            let value = frame.convert(result, net.width, net.signed, false, false);
            frame.line(format!(
                "llg_net_write_driven(&{}, {slot}, {});",
                net.c_name, value.code
            ));
            frame.discard(value);
        }
        IrInitStep::Execute {
            body, random_scope, ..
        } => {
            // The model initialization frame is an ordinary C function, not
            // a coroutine, so a suspending body cannot be represented here.
            if crate::sim::execution::effects_for_initializer(
                model,
                dispatch,
                std::slice::from_ref(body),
            )
            .contains(&crate::sim::execution::ExecutionEffect::Suspend)
            {
                return Err("static declaration initializer cannot suspend".to_owned());
            }
            if let Some(scope) = random_scope {
                frame.line(format!(
                    "llg_rng_initializer_scope_begin({});",
                    crate::sim::emit_c::constants::c_string_literal(scope)
                ));
            }
            frame.statement(body)?;
            if random_scope.is_some() {
                frame.line("llg_rng_initializer_scope_end();");
            }
        }
        IrInitStep::Initialize(initialization) => {
            if initialization.phase() != IrInitPhase::BeforeProcesses {
                return Ok(());
            }
            if let Some(scope) = initialization.random_scope() {
                frame.line(format!(
                    "llg_rng_initializer_scope_begin({});",
                    crate::sim::emit_c::constants::c_string_literal(scope)
                ));
            }
            if let IrInitTarget::Fixed(lhs) = initialization.target() {
                frame.statement(&IrStmt::Assign {
                    lhs: *lhs.clone(),
                    rhs: initialization.value().clone(),
                    nba: false,
                })?;
                if initialization.random_scope().is_some() {
                    frame.line("llg_rng_initializer_scope_end();");
                }
                return Ok(());
            }
            let target = match initialization.target() {
                IrInitTarget::Fixed(_) => unreachable!("fixed initializer emitted above"),
                IrInitTarget::Signal(index) => {
                    let signal = model.signal(*index);
                    Binding {
                        address: format!("&{}", signal.c_name),
                        width: signal.ty.width(),
                        signed: signal.ty.signed(),
                        two_state: signal.ty.two_state(),
                        shortreal: matches!(signal.ty, IrType::Real { shortreal: true }),
                        automatic: false,
                    }
                }
                IrInitTarget::StaticLocal { name, .. } => frame
                    .lookup(name)
                    .ok_or_else(|| format!("unknown static initializer target {name}"))?,
            };
            let value = frame.expression(initialization.value())?;
            set_initial(frame, target, value);
            if initialization.random_scope().is_some() {
                frame.line("llg_rng_initializer_scope_end();");
            }
        }
    }
    Ok(())
}

/// The one contiguous run of non-Z bits of a net start value, when it is
/// narrower than the net: its low bit and its bits as a constant of the run's
/// width.
fn narrow_driven_run(value: &IrConst, net_width: u32) -> Option<(u32, IrConst)> {
    let width = value.width();
    if width != net_width || value.fill().is_some() || value.real_value().is_some() {
        return None;
    }
    let bit = |plane: &[u64], index: u32| {
        plane
            .get((index / 64) as usize)
            .is_some_and(|word| word >> (index % 64) & 1 != 0)
    };
    let low = (0..width).find(|index| !bit(value.z_mask(), *index))?;
    let high = (low..width)
        .take_while(|index| !bit(value.z_mask(), *index))
        .last()?;
    if high - low + 1 == width || (high + 1..width).any(|index| !bit(value.z_mask(), index)) {
        return None;
    }
    let span = high - low + 1;
    let limbs = span.div_ceil(64) as usize;
    let mut planes = [vec![0u64; limbs], vec![0u64; limbs]];
    for index in 0..span {
        let (limb, offset) = ((index / 64) as usize, index % 64);
        if bit(value.bits(), low + index) {
            planes[0][limb] |= 1 << offset;
        }
        if bit(value.x_mask(), low + index) {
            planes[1][limb] |= 1 << offset;
        }
    }
    let [bits, x] = planes;
    let part = IrConst::packed(bits, x, vec![0; limbs], span, false, None).ok()?;
    Some((low, part))
}

/// The cells of `array` that store a plain group's value
/// (`IrNetArray::stored`), as `(first, count)` runs of consecutive cells.
fn stored_cell_runs(array: &crate::sim::ir::IrArray) -> Vec<(u64, u64)> {
    let mut runs: Vec<(u64, u64)> = Vec::new();
    for (element, _) in array.net.iter().flat_map(|net| &net.stored) {
        match runs.last_mut() {
            Some((first, count)) if *first + *count == *element => *count += 1,
            _ => runs.push((*element, 1)),
        }
    }
    runs
}

#[cfg(test)]
mod storage_table_tests {
    use super::{fill_value, ArrayBlock, FillRow, StorageBlock, StorageTables};

    #[test]
    fn fill_rows_keep_their_order_and_each_fill_digit() {
        let row = |name: &str, total, width, signed, fill| FillRow {
            name: name.to_owned(),
            total,
            width,
            signed,
            fill,
        };
        let mut tables = StorageTables::default();
        let table = tables.fill_table(&[row("G_b", 3, 8, true, 2), row("G_a", 2, 70, false, 0)]);
        let again = tables.fill_table(&[row("G_z", 4, 1, false, 3), row("G_y", 1, 1, false, 3)]);
        let source = &tables.source;
        assert_eq!(source.matches("} llg_array_fill_t;").count(), 1, "{source}");
        assert!(source.contains(&format!(
            "static const llg_array_fill_t {table}[2] = {{\n    {{ G_b, 3ULL, 8u, 2u, 1 }},\n    {{ G_a, 2ULL, 70u, 0u, 0 }},\n}};"
        )));
        assert_ne!(table, again);
        // The digits build exactly the values the per-array loops build.
        assert_eq!(fill_value(0, "w", "s"), "sv4_from_u64(0, w, s)");
        assert_eq!(fill_value(2, "w", "s"), "sv4_x(w, s)");
        assert_eq!(fill_value(3, "w", "s"), "sv4_fill(3, w, s)");
    }

    #[test]
    fn arrays_keep_their_order_in_one_table_loop() {
        let mut block = ArrayBlock::default();
        block.push("G_a", 4, 8, false, false, true);
        block.push("G_two", 3, 70, true, true, false);
        block.push("G_b", 2, 8, false, false, true);
        let mut tables = StorageTables::default();
        let (mut init, mut destroy) = (String::new(), String::new());
        block.flush(&mut tables, &mut init, &mut destroy);
        let source = &tables.source;
        assert_eq!(
            source.matches("} llg_array_storage_t;").count(),
            1,
            "{source}"
        );
        // Grouping by representation would bind G_b before G_two. An array
        // without a contents marker has none in its row.
        assert!(source.contains(
            "static const llg_array_storage_t llg_storage_0[3] = {\n    { G_a, &G_a_llg_contents_dep, 4ULL, 8u, 2u, 0 },\n    { G_two, NULL, 3ULL, 70u, 0u, 1 },\n    { G_b, &G_b_llg_contents_dep, 2ULL, 8u, 2u, 0 },\n};"
        ), "{source}");
        assert!(
            init.contains("if (_llg_a->fill == 0) {\n                sv4_from_u64_to(&_llg_a->cells[_i], 0, _llg_a->cell_width, _llg_a->cell_signed);\n            } else {\n                sv4_x_to(&_llg_a->cells[_i], _llg_a->cell_width, _llg_a->cell_signed);\n            }"),
            "{init}"
        );
        assert!(init.contains(
            "if (_llg_a->contents) llg_dependency_bind(&_llg_a->cells[_i], _llg_a->contents);"
        ));
        assert!(
            destroy.contains("if (_llg_a->contents) sv4_destroy(_llg_a->contents);"),
            "{destroy}"
        );
        let (mut again_init, mut again_destroy) = (String::new(), String::new());
        block.flush(&mut tables, &mut again_init, &mut again_destroy);
        assert!(again_init.is_empty() && again_destroy.is_empty());
        // A run of one keeps the array's own loop; one fill digit needs no test.
        block.push("G_one", 3, 70, true, true, true);
        let (mut one_init, mut one_destroy) = (String::new(), String::new());
        block.flush(&mut tables, &mut one_init, &mut one_destroy);
        assert!(
            one_init.contains("for (uint64_t _i = 0; _i < 3ULL; ++_i) {"),
            "{one_init}"
        );
        assert!(one_init.contains("llg_dependency_bind(&G_one[_i], &G_one_llg_contents_dep);"));
        assert!(one_destroy.contains("sv4_destroy(&G_one[_i]);"));
        // Without a contents marker a lone array binds nothing.
        block.push("G_lone", 3, 70, true, true, false);
        let (mut lone_init, mut lone_destroy) = (String::new(), String::new());
        block.flush(&mut tables, &mut lone_init, &mut lone_destroy);
        assert!(
            !lone_init.contains("llg_dependency_bind") && !lone_init.contains("_llg_contents_dep"),
            "{lone_init}"
        );
        assert!(lone_destroy.contains("sv4_destroy(&G_lone[_i]);"));
        // A table whose arrays all keep their markers tests none of them;
        // one whose arrays keep none names no marker at all.
        block.push("G_c", 2, 8, false, false, true);
        block.push("G_d", 5, 9, true, false, true);
        let (mut x_init, mut x_destroy) = (String::new(), String::new());
        block.flush(&mut tables, &mut x_init, &mut x_destroy);
        assert!(
            x_init
                .contains("sv4_x_to(&_llg_a->cells[_i], _llg_a->cell_width, _llg_a->cell_signed);")
                && !x_init.contains("_llg_a->fill")
                && x_init.contains(
                    "\n            llg_dependency_bind(&_llg_a->cells[_i], _llg_a->contents);"
                )
                && !x_init.contains("if (_llg_a->contents)"),
            "{x_init}"
        );
        block.push("G_e", 2, 8, false, false, false);
        block.push("G_f", 5, 9, true, false, false);
        let (mut quiet_init, mut quiet_destroy) = (String::new(), String::new());
        block.flush(&mut tables, &mut quiet_init, &mut quiet_destroy);
        assert!(
            !quiet_init.contains("contents") && !quiet_destroy.contains("contents"),
            "{quiet_init}{quiet_destroy}"
        );
    }

    #[test]
    fn groups_of_two_or_more_become_loops_and_singletons_stay_direct() {
        let mut block = StorageBlock::default();
        block.push("G_a", 8, false, false);
        block.push("G_r", 0, false, false);
        block.push("G_b", 8, false, false);
        block.push("G_wide", 70, true, true);
        block.push("G_s", 0, false, false);
        let mut tables = StorageTables::default();
        let (mut init, mut destroy) = (String::new(), String::new());
        block.flush(&mut tables, &mut init, &mut destroy);

        assert!(tables
            .source
            .contains("static sv4_t* const llg_storage_0[2] = {\n    &G_a, &G_b,\n};"));
        assert!(tables
            .source
            .contains("static double* const llg_storage_1[2] = {\n    &G_r, &G_s,\n};"));
        assert!(
            init.contains("sv4_x_to(llg_storage_0[_llg_n], 8, 0);"),
            "{init}"
        );
        assert!(init.contains("*llg_storage_1[_llg_n] = 0.0;"), "{init}");
        assert!(init.contains("(&G_wide, "), "{init}");
        assert!(
            destroy.contains("sv4_destroy(llg_storage_0[_llg_n]);"),
            "{destroy}"
        );
        assert!(destroy.contains("sv4_destroy(&G_wide);"), "{destroy}");
        assert!(
            !destroy.contains("llg_storage_1"),
            "reals own no payload: {destroy}"
        );
        // Flushing leaves the block empty for the next storage section.
        let (mut again_init, mut again_destroy) = (String::new(), String::new());
        block.flush(&mut tables, &mut again_init, &mut again_destroy);
        assert!(again_init.is_empty() && again_destroy.is_empty());
    }
}
