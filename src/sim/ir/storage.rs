//! Storage.

use super::*;

/// One lowered signal (or real companion): a global `sv4_t`/`double`.
#[derive(Clone, Debug, PartialEq)]
pub struct IrSignal {
    pub(in crate::sim) fixed_default: Option<IrConst>,
    pub(in crate::sim) c_name: String,
    /// Original HDL hierarchy, with ASCII unit-separator bytes between path
    /// components. `None` marks synthesized storage that must not be
    /// waveform-visible (compiler-internal state).
    pub(in crate::sim) hdl_name: Option<String>,
    pub(in crate::sim) ty: IrType,
    /// For members of a collapsed inout-net group: `(group index, driver
    /// slot)`.  `c_name` is then `<net>.resolved`.
    pub(in crate::sim) net_driver: Option<(usize, usize)>,
    /// Bit-level canonical network memberships for a true SystemVerilog net
    /// alias. Each entry identifies one signal bit and the resolved group bit
    /// that owns its electrical value.
    pub(in crate::sim) net_alias: Vec<IrNetAliasBinding>,
    /// Canonical storage for a reference alias or a collapsed port sink: a
    /// variable or a whole resolved net's cell; never another alias.
    pub(in crate::sim) alias: Option<usize>,
    /// Storage pruning marker (`unused_storage` pass): the declaration is
    /// skipped when set.  Indices are NEVER remapped.
    pub(in crate::sim) omit: bool,
}

impl IrSignal {
    /// A variable, not a net: no resolved net stores or aliases it.
    pub(in crate::sim) fn is_variable(&self) -> bool {
        self.net_driver.is_none() && self.net_alias.is_empty()
    }

    pub fn new(
        c_name: String,
        hdl_name: Option<String>,
        ty: IrType,
        net_driver: Option<(usize, usize)>,
    ) -> Result<Self, IrValidationError> {
        if let IrType::Packed { width, .. } = ty {
            validate_width("signal.ty", width)?;
        }
        Ok(Self {
            c_name,
            hdl_name,
            fixed_default: None,
            ty,
            net_driver,
            net_alias: Vec::new(),
            alias: None,
            omit: false,
        })
    }

    pub fn c_name(&self) -> &str {
        &self.c_name
    }
    pub fn hdl_name(&self) -> Option<&str> {
        self.hdl_name.as_deref()
    }
    pub fn ty(&self) -> IrType {
        self.ty
    }
    pub fn net_driver(&self) -> Option<(usize, usize)> {
        self.net_driver
    }
    pub fn net_alias(&self) -> &[IrNetAliasBinding] {
        &self.net_alias
    }
    pub fn is_omitted(&self) -> bool {
        self.omit
    }

    /// The one run `(group, slot, group_bit)` of a net alias view whose
    /// bindings map its whole width, in order, onto consecutive bits of one
    /// group driver slot; `None` for a signal without bindings, a view of
    /// several runs and a view that leaves bits uncovered. Such a view's
    /// value is always its group's bits, so it needs no storage of its own.
    pub fn net_view_part(&self) -> Option<(usize, usize, u32)> {
        let width = self.ty.width();
        let first = self.net_alias.first()?;
        if width == 0 || self.net_alias.len() != width as usize {
            return None;
        }
        let low = first.group_bit.checked_sub(first.signal_bit)?;
        let mut seen = vec![false; width as usize];
        for binding in &self.net_alias {
            let bit = binding.signal_bit as usize;
            if binding.group != first.group
                || binding.slot != first.slot
                || bit >= seen.len()
                || seen[bit]
                || low.checked_add(binding.signal_bit) != Some(binding.group_bit)
            {
                return None;
            }
            seen[bit] = true;
        }
        Some((first.group, first.slot, low))
    }
}

/// One bit-level membership in a canonical true-net-alias network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrNetAliasBinding {
    pub(in crate::sim) group: usize,
    pub(in crate::sim) slot: usize,
    pub(in crate::sim) signal_bit: u32,
    pub(in crate::sim) group_bit: u32,
}

impl IrNetAliasBinding {
    pub fn group(&self) -> usize {
        self.group
    }

    pub fn signal_bit(&self) -> u32 {
        self.signal_bit
    }

    pub fn slot(&self) -> usize {
        self.slot
    }

    pub fn group_bit(&self) -> u32 {
        self.group_bit
    }
}

/// Equal-strength resolution rule for a simulated net group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrNetKind {
    Wire,
    Wand,
    Wor,
    Tri0,
    Tri1,
    Supply0,
    Supply1,
}

impl IrNetKind {
    /// Packed fill state (0, 1 or 3 = Z) of a net of this kind with no
    /// active driver: pull and supply nets hold their constant value.
    pub const fn undriven_fill(self) -> u8 {
        match self {
            Self::Tri0 | Self::Supply0 => 0,
            Self::Tri1 | Self::Supply1 => 1,
            Self::Wire | Self::Wand | Self::Wor => 3,
        }
    }

    pub const fn c_value(self) -> &'static str {
        match self {
            Self::Wire => "LLG_RESOLVE_WIRE",
            Self::Wand => "LLG_RESOLVE_WAND",
            Self::Wor => "LLG_RESOLVE_WOR",
            Self::Tri0 => "LLG_RESOLVE_TRI0",
            Self::Tri1 => "LLG_RESOLVE_TRI1",
            Self::Supply0 => "LLG_RESOLVE_SUPPLY0",
            Self::Supply1 => "LLG_RESOLVE_SUPPLY1",
        }
    }
}

/// A resolved net group: either one collapsed inout net with a driver slot
/// per member, or one wired net with a slot per continuous-assignment site.
#[derive(Clone, Debug, PartialEq)]
pub struct IrNetGroup {
    /// C name of the `llg_net_t` global (e.g. `g_net_0`); driver cells are
    /// `{c_name}__cells[i]`.
    pub(in crate::sim) c_name: String,
    pub(in crate::sim) width: u32,
    pub(in crate::sim) signed: bool,
    pub(in crate::sim) kind: IrNetKind,
    pub(in crate::sim) n_drivers: usize,
    /// Per-slot `(strength0, strength1)` levels on the IEEE 1800 strength
    /// scale (high impedance 0 through supply 7). Ordinary unspecified
    /// continuous assignments use strong/strong (6, 6).
    pub(in crate::sim) driver_strengths: Vec<(u8, u8)>,
    /// Optional propagation delay applied after all driver slots resolve.
    pub(in crate::sim) propagation_delay: Option<IrTransitionDelay>,
    /// Ascending bit offsets, each in `1..width`, where a separately driven
    /// part of a delayed group starts: each part schedules its net delay as
    /// one vector (decision S2-D3). Empty when the whole group is one part.
    pub(in crate::sim) propagation_segments: Vec<u32>,
    /// A delayed or module-path destination group with a driver starts at X
    /// until its first delayed transition (decision S2-D10).
    pub(in crate::sim) starts_unknown: bool,
    /// `(low bit, bit count)` runs an undelayed wire, wand or wor group's
    /// drivers write, without a constant driver's z bits (decision T0-D4).
    /// Those bits start at X, the output of drivers that have
    /// not evaluated yet (6.7), until the first driver write resolves the
    /// group (decision T0-D3). Empty for every other group.
    pub(in crate::sim) driven_runs: Vec<(u32, u32)>,
    /// The net delay is runtime-valued: a `SetNetDelay` updater stores it
    /// before any driver runs (decision S2-D9).
    pub(in crate::sim) runtime_delay: bool,
    /// Two-state signal holding the resolved strength view (eight bits per
    /// net bit), present only when a `%v` consumer reads this net.
    pub(in crate::sim) strength_view: Option<usize>,
    /// The leading member slots of a bit-level alias group, which no write
    /// targets (its sources have slots of their own): only the other slots
    /// count as drivers when the runtime decides to defer a resolution
    /// (`llg_net_t.silent_slots`). 0 for every other group.
    pub(in crate::sim) silent_slots: usize,
    /// A plain group: every bit has exactly one strong, undelayed driver
    /// and nothing reads its drivers or strengths
    /// (`codegen/lowering/plain_groups.rs`). Its drivers store into the
    /// resolved value (`llg_net_store_bits`, `llg_net_store_bits_v`), so it
    /// has no driver slot, resolution or deferral; its views, readers and
    /// tables stay those of a group.
    pub(in crate::sim) plain: bool,
    /// The net-array cell `(array, element)` that holds the value of this
    /// plain group, which is exactly that cell (`plain_groups/cells.rs`):
    /// the group's signals are storage aliases of the cell, so nothing
    /// names the group and it has no `llg_net_t`.
    pub(in crate::sim) stored_cell: Option<(usize, u64)>,
}

impl IrNetGroup {
    pub fn new(
        c_name: String,
        width: u32,
        signed: bool,
        kind: IrNetKind,
        n_drivers: usize,
    ) -> Result<Self, IrValidationError> {
        validate_width("net_group.width", width)?;
        if n_drivers == 0 {
            return Err(IrValidationError::new(
                "net_group.n_drivers",
                "net group has no drivers",
            ));
        }
        if n_drivers > LLG_MAX_NET_DRIVERS {
            return Err(IrValidationError::new(
                "net_group.n_drivers",
                "net group driver count exceeds the runtime integer range",
            ));
        }
        Ok(Self {
            c_name,
            width,
            signed,
            kind,
            n_drivers,
            driver_strengths: vec![(6, 6); n_drivers],
            propagation_delay: None,
            propagation_segments: Vec::new(),
            starts_unknown: false,
            driven_runs: Vec::new(),
            runtime_delay: false,
            strength_view: None,
            silent_slots: 0,
            plain: false,
            stored_cell: None,
        })
    }

    pub fn c_name(&self) -> &str {
        &self.c_name
    }
    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn signed(&self) -> bool {
        self.signed
    }
    pub fn kind(&self) -> IrNetKind {
        self.kind
    }
    pub fn driver_count(&self) -> usize {
        self.n_drivers
    }

    pub fn propagation_delay(&self) -> Option<IrTransitionDelay> {
        self.propagation_delay
    }

    pub fn propagation_segments(&self) -> &[u32] {
        &self.propagation_segments
    }

    pub fn starts_unknown(&self) -> bool {
        self.starts_unknown
    }

    pub fn driven_runs(&self) -> &[(u32, u32)] {
        &self.driven_runs
    }

    pub fn runtime_delay(&self) -> bool {
        self.runtime_delay
    }
}

/// Consecutive net-array cells that no structural driver, alias, selected
/// connection or force target reaches. Each cell (and every whole-array inout
/// peer of it) is an undriven net of `kind`, so its value is the constant
/// `kind.undriven_fill()` and it needs no electrical object or generated code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IrNetCellRun {
    pub(in crate::sim) first: u64,
    pub(in crate::sim) count: u64,
    pub(in crate::sim) kind: IrNetKind,
}

/// Electrical layout of a net array. Every cell is exactly one entry of
/// `IrArray::net_elements` or of `stored`, or covered by exactly one of
/// `constant_cells`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IrNetArray {
    /// Ascending, disjoint runs of undriven cells.
    pub(in crate::sim) constant_cells: Vec<IrNetCellRun>,
    /// `(element, signal)`, ascending by element: cells that are the
    /// storage of a plain group's value (`IrNetGroup::stored_cell`). The
    /// signal is the variable whose `c_name` names the cell; its drivers
    /// store into it like into a variable, it starts X (decision T0-D3)
    /// and the array declares and releases it.
    pub(in crate::sim) stored: Vec<(u64, usize)>,
}

/// How a waveform dump names the cells of an array.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::sim) enum IrCellNames {
    /// `a[3]`, with each declared index.
    Indexed,
    /// `a__i3`: a member array of a record stored as a column only because
    /// the design selects it ([`crate::sim::ir::LLG_RECORD_COLUMN_MIN_CELLS`]),
    /// named like the leaf the cell would otherwise be, so a dump does not
    /// depend on that choice.
    RecordLeaf,
    /// `x`: the one-cell column of a scalar member of such a record.
    RecordScalar,
}

/// A lowered unpacked array: flat `sv4_t` storage plus linearization data.
#[derive(Clone, Debug, PartialEq)]
pub struct IrArray {
    /// Spelling of the cells in a waveform dump.
    pub(in crate::sim) cell_names: IrCellNames,
    /// Lexical activation storage, declared by `FixedArrayDeclare`.
    pub(in crate::sim) activation: bool,
    /// Descriptor storage regardless of extent: a column of a column-layout
    /// record (RTL-101), so record values move one descriptor per column.
    pub(in crate::sim) descriptor: bool,
    /// Present for a net array (dense storage published from resolved nets).
    pub(in crate::sim) net: Option<IrNetArray>,
    /// Array cells that observe a canonical resolved net signal:
    /// `(element, signal)`, ascending by element.
    pub(in crate::sim) net_elements: Vec<(u64, usize)>,
    /// Typed default for a fixed aggregate element, before declaration initialization.
    pub(in crate::sim) element_default: Option<IrConst>,
    /// Whole packed image the cells of a descriptor column start from, when
    /// a member initializer gives them different values (SV 7.2.2). Unlike
    /// `element_default`, it is written once per allocation, so every cell
    /// is materialized.
    pub(in crate::sim) initial_cells: Option<IrConst>,
    /// Default-uninitialized element value read through an invalid index
    /// (SV 7.4.6). Differs from `packed_default` only for mixed-state
    /// aggregate elements; member initializers are excluded.
    pub(in crate::sim) element_uninitialized: Option<IrConst>,
    pub(in crate::sim) c_name: String,
    /// Original HDL hierarchical name (before C-identifier sanitization).
    pub(in crate::sim) hdl_name: String,
    pub(in crate::sim) elem_width: u32,
    pub(in crate::sim) signed: bool,
    pub(in crate::sim) two_state: bool,
    /// Native real elements use `double` storage rather than `sv4_t`.
    pub(in crate::sim) real: bool,
    /// `true` for shortreal elements; writes round through a C float.
    pub(in crate::sim) shortreal: bool,
    /// `(left, right)` per declared dimension, in declaration order.
    pub(in crate::sim) dims: Vec<(i32, i32)>,
    /// Total element count (product of dimension sizes).
    pub(in crate::sim) total: u64,
    /// A static dense array whose cells a sampled expression selects keeps
    /// a runtime Preponed image of every cell (IEEE 1800-2009 16.5.1);
    /// sampled reads index the image. Descriptor arrays keep their own
    /// saved cells instead, and every other array pays nothing.
    pub(in crate::sim) sampled_image: bool,
    /// Something waits on the array as a whole (`IrDependency::ArrayContents`:
    /// a run-time index, a whole-array read) or may through a virtual
    /// interface, so the array keeps a contents marker that every cell write
    /// toggles. Readers of a cell at a constant index wait on the cell itself;
    /// without this flag a cell write publishes nothing array-wide. Set on
    /// the optimized model, just before rendering
    /// (`codegen/lowering/array_markers.rs`).
    pub(in crate::sim) contents_marker: bool,
    /// Something waits on one of its cells at a constant index
    /// (`IrDependency::ArrayElement`), or may through a virtual interface.
    /// The waiters of the cells of such a dense array wake after the waiters
    /// of other storage changed in the same check, where the cells' change
    /// markers used to wake them (`llg_cells_settle_late`). Set with
    /// `contents_marker`.
    pub(in crate::sim) cell_waits: bool,
    /// A view of the array of an unpacked interface member, bound for one
    /// statement to the instance a virtual-interface handle selects
    /// ([`super::IrStmt::InterfaceBind`]): it has the member's shape but no
    /// storage, declaration or initialization of its own.
    pub(in crate::sim) bound: bool,
}

impl IrArray {
    pub fn new(
        c_name: String,
        hdl_name: String,
        elem_width: u32,
        signed: bool,
        dims: Vec<(i32, i32)>,
    ) -> Result<Self, IrValidationError> {
        validate_width("array.elem_width", elem_width)?;
        if dims.is_empty() {
            return Err(IrValidationError::new(
                "array.dims",
                "array has no dimensions",
            ));
        }
        let mut total = 1u64;
        for (index, (left, right)) in dims.iter().copied().enumerate() {
            let extent = (i64::from(left) - i64::from(right))
                .unsigned_abs()
                .checked_add(1)
                .ok_or_else(|| {
                    IrValidationError::new(
                        format!("array.dims[{index}]"),
                        "dimension extent overflows u64",
                    )
                })?;
            total = total.checked_mul(extent).ok_or_else(|| {
                IrValidationError::new(
                    format!("array.dims[{index}]"),
                    "dimension product overflows u64",
                )
            })?;
        }
        if total > LLG_MAX_FIXED_ARRAY_CELLS {
            return Err(IrValidationError::new(
                "array.dims",
                format!(
                    "fixed-array cell count {total} exceeds selected cell-wise storage limit {LLG_MAX_FIXED_ARRAY_CELLS}"
                ),
            ));
        }
        Ok(Self {
            cell_names: IrCellNames::Indexed,
            c_name,
            hdl_name,
            activation: false,
            descriptor: false,
            net: None,
            net_elements: Vec::new(),
            element_default: None,
            initial_cells: None,
            element_uninitialized: None,
            elem_width,
            signed,
            two_state: false,
            real: false,
            shortreal: false,
            dims,
            total,
            sampled_image: false,
            contents_marker: false,
            cell_waits: false,
            bound: false,
        })
    }

    /// Value read through an invalid index and streamed for a `with`
    /// selection outside the bounds: the element's default-uninitialized
    /// value, keeping two-state members of aggregate elements at zero.
    pub(in crate::sim) fn element_fallback(&self) -> IrConst {
        self.element_uninitialized
            .clone()
            .unwrap_or_else(|| IrConst::integral_default(self.elem_width, self.two_state))
    }

    /// The linear cell (row-major, the offset generated code indexes) that
    /// constant in-range `indices` select, one per dimension.
    pub(in crate::sim) fn constant_cell(&self, indices: &[IrExpr]) -> Option<u64> {
        constant_cell(&self.dims, indices)
    }

    /// The signal that publishes cell `element` (`net_elements`).
    pub(in crate::sim) fn net_element_signal(&self, element: u64) -> Option<usize> {
        self.net_elements
            .binary_search_by_key(&element, |(cell, _)| *cell)
            .ok()
            .map(|position| self.net_elements[position].1)
    }

    /// Net arrays keep dense storage: each published cell is the target of
    /// its electrical view.
    pub(in crate::sim) fn is_net(&self) -> bool {
        self.net.is_some() || !self.net_elements.is_empty()
    }

    /// Whether this array is model-global storage: neither activation
    /// storage nor a bound view of another array.
    pub(in crate::sim) fn is_model_storage(&self) -> bool {
        !self.activation && !self.bound
    }

    /// Whether waveform dumps register this array's cells
    /// ([`super::LLG_MAX_WAVE_ARRAY_CELLS`]).
    pub(in crate::sim) fn waveform_dumped(&self) -> bool {
        self.total <= super::LLG_MAX_WAVE_ARRAY_CELLS
    }

    pub(in crate::sim) fn sparse(&self) -> bool {
        !self.real
            && !self.is_net()
            && (self.activation
                || self.descriptor
                || self.total > LLG_DENSE_FIXED_ARRAY_CELLS
                || self
                    .total
                    .checked_mul(u64::from(self.elem_width))
                    .is_none_or(|width| width > u64::from(crate::sim::emit_c::LLG_MAX_WIDTH)))
    }

    /// Whether a sampled expression may select a cell: descriptor arrays
    /// keep their cells' Preponed values, and any other static array can
    /// keep an image. Automatic arrays are not sampled (16.9.3).
    pub(in crate::sim) fn sampleable_cells(&self) -> bool {
        self.sparse() || !self.activation
    }

    /// The C name of the Preponed cell image of a `sampled_image` array.
    pub(in crate::sim) fn sampled_image_name(&self) -> String {
        format!("{}_llg_sampled", self.c_name)
    }

    pub(in crate::sim) fn cell_address(&self, index: &str) -> String {
        if self.sparse() {
            format!("llg_fixed_array_cell(&{}, {index})", self.c_name)
        } else {
            format!("&{}[{index}]", self.c_name)
        }
    }

    pub fn c_name(&self) -> &str {
        &self.c_name
    }
    pub fn hdl_name(&self) -> &str {
        &self.hdl_name
    }
    pub fn elem_width(&self) -> u32 {
        self.elem_width
    }
    pub fn signed(&self) -> bool {
        self.signed
    }
    pub fn dims(&self) -> &[(i32, i32)] {
        &self.dims
    }
    pub fn total(&self) -> u64 {
        self.total
    }

    /// Return the source spelling of one flattened element using each
    /// declaration's actual left/right bounds.  The flat order is row-major
    /// with the leftmost dimension slowest, matching Verilog indexing.
    pub fn waveform_element_name(&self, index: u64) -> Option<String> {
        if index >= self.total {
            return None;
        }
        if self.cell_names == IrCellNames::RecordScalar {
            return Some(self.hdl_name.clone());
        }
        let mut remainder = index;
        let mut indices = vec![0i64; self.dims.len()];
        for dimension in (0..self.dims.len()).rev() {
            let (left, right) = self.dims[dimension];
            let extent = (i64::from(left) - i64::from(right))
                .unsigned_abs()
                .checked_add(1)?;
            let offset = remainder % extent;
            remainder /= extent;
            let offset = i64::try_from(offset).ok()?;
            indices[dimension] = if left >= right {
                i64::from(left) - offset
            } else {
                i64::from(left) + offset
            };
        }
        let mut name = self.hdl_name.clone();
        for index in indices {
            if self.cell_names == IrCellNames::RecordLeaf {
                name.push_str("__i");
                name.push_str(&index.to_string());
            } else {
                name.push('[');
                name.push_str(&index.to_string());
                name.push(']');
            }
        }
        Some(name)
    }
}

/// The linear cell (row-major, the offset generated code indexes) that constant in-range
/// `indices` select in an array of dimensions `dims` (`(left, right)` per dimension).
pub(in crate::sim) fn constant_cell(dims: &[(i32, i32)], indices: &[IrExpr]) -> Option<u64> {
    if indices.len() != dims.len() {
        return None;
    }
    let mut offset = 0u64;
    for (index, &(left, right)) in indices.iter().zip(dims) {
        let index = index.constant_index()?;
        if index < i64::from(left.min(right)) || index > i64::from(left.max(right)) {
            return None;
        }
        let position = i64::from(left).abs_diff(index);
        let extent = i64::from(left).abs_diff(i64::from(right)) + 1;
        offset = offset.checked_mul(extent)?.checked_add(position)?;
    }
    Some(offset)
}
