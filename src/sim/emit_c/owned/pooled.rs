//! Pooled scalars: C scalars of fixed types that live only while one
//! construct renders (a conditional chain's state, a run-time index, a select
//! plan, a condition, a real or string temporary, an array cell's address) or
//! one lexical block runs (a local's frame cell, a C-stack frame's cell node
//! and value-scope mark). A
//! per-site declaration would give every site a stack slot of its own: an
//! unoptimized build keeps every declared local, and an optimized one cannot
//! share an address-taken local of one scope. A pool reuses one variable per
//! type and free slot instead, so a frame holds as many of them as are live
//! at once, not one per site. The formatter argument array is one per frame
//! for the same reason, sized for its longest use.
//!
//! A slot is released explicitly (`Frame::release_pooled`, a condition right
//! after its one test: `Frame::release_scalar`, a local cell at the end of its
//! block: `Frame::end_block`, a C-stack region mark at the region's close) or
//! when the statement that reserved it ends (`Frame::statement`), unless it is
//! sticky (a native temporary, released when it is discarded): every pooled
//! name is named only by code emitted before then. Slots of a C-stack frame
//! are C locals at the top of the body; a cell or mark is a placeholder until
//! the body is taken (`Frame::reserve_cell`). In a coroutine frame a slot's variable is a C local
//! while no suspension lies between its reservation and its release, and a
//! root frame field otherwise, so its value survives the resume; the name is
//! a placeholder until the frame's body is finished. A C local's address is
//! taken only within that range, so nothing can keep it across a suspension
//! (the frame lint accepts pooled names for that reason), and a hot loop
//! keeps its index and plan in registers rather than in the frame. An array
//! cell's address, which the collector map must list while a suspension can
//! see it (`frame_layout::gc_slot_kind`), is declared per site in a
//! coroutine: pooled fields are declared once the body is finished, after
//! every resume state, so the map would not list them. A string temporary
//! addresses value-scope storage, which the map never lists.

use super::*;

/// The C types a pool holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pooled {
    /// `uint32_t`: a conditional chain's state and kept flag.
    U32,
    /// `int32_t`: a condition's truth, a run-time dimension index's validity.
    I32,
    /// `int64_t`: a run-time dimension index, written through its address.
    I64,
    /// `uint64_t`: a run-time bit index.
    U64,
    /// `double`: a real temporary or a coroutine's real local cell.
    Double,
    /// `sv4_t`: a local cell of 1 to 64 bits, which owns nothing
    /// (`Frame::plain_frame_cell`), or a C-stack frame's wider packed cell
    /// (`Frame::frame_cell`).
    Value,
    /// `llg_value_scope_t`: the scope node of a C-stack frame's packed cell
    /// that owns memory (`Frame::frame_cell`). A coroutine's node lives in its
    /// block's frame layout instead: a C local cannot outlive a return the
    /// runtime drains later.
    Node,
    /// `sv4_select_plan_t`: a packed select chain's plan, passed by address.
    SelectPlan,
    /// `llg_value_scope_t*`: a native temporary's scope, or a C-stack
    /// frame's value-scope region mark (`regions.rs`).
    Scope,
    /// `llg_string_t*`: a string temporary.
    String,
    /// `sv4_t*`, `const sv4_t*`, `double*`, `const double*`: an array cell.
    Cell,
    ConstCell,
    RealCell,
    ConstRealCell,
}

const POOLED: [Pooled; 14] = [
    Pooled::U32,
    Pooled::I32,
    Pooled::I64,
    Pooled::U64,
    Pooled::Double,
    Pooled::Value,
    Pooled::Node,
    Pooled::SelectPlan,
    Pooled::Scope,
    Pooled::String,
    Pooled::Cell,
    Pooled::ConstCell,
    Pooled::RealCell,
    Pooled::ConstRealCell,
];

impl Pooled {
    fn index(self) -> usize {
        self as usize
    }
    /// The C type, the declaration's initializer and the name stem.
    fn spelling(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::U32 => ("uint32_t", "0u", "u32"),
            Self::I32 => ("int32_t", "0", "i32"),
            Self::I64 => ("int64_t", "0", "i64"),
            Self::U64 => ("uint64_t", "0u", "u64"),
            Self::Double => ("double", "0.0", "d"),
            Self::Value => ("sv4_t", "{0}", "v"),
            Self::Node => ("llg_value_scope_t", "{0}", "n"),
            Self::SelectPlan => ("sv4_select_plan_t", "{0}", "sp"),
            Self::Scope => ("llg_value_scope_t*", "NULL", "vs"),
            Self::String => ("llg_string_t*", "NULL", "s"),
            Self::Cell => ("sv4_t*", "NULL", "c"),
            Self::ConstCell => ("const sv4_t*", "NULL", "cc"),
            Self::RealCell => ("double*", "NULL", "r"),
            Self::ConstRealCell => ("const double*", "NULL", "cr"),
        }
    }
    fn c_type(self) -> &'static str {
        self.spelling().0
    }
    fn zero(self) -> &'static str {
        self.spelling().1
    }
    /// Whether a coroutine frame's collector map must list the variable
    /// while a suspension can see it (`frame_layout::gc_slot_kind`): a
    /// coroutine frame declares such a type per site instead (module docs).
    fn collected(self) -> bool {
        matches!(
            self,
            Self::Cell | Self::ConstCell | Self::RealCell | Self::ConstRealCell
        )
    }
    fn local(self, slot: usize) -> String {
        format!("_llg_p{}_{slot}", self.spelling().2)
    }
    fn field(self, slot: usize) -> String {
        match self {
            // Named like every other field addressing value-scope storage,
            // which `FrameLayout::compute_gc_map` never lists.
            Self::String => format!("_llg_native_q{}_{slot}", self.spelling().2),
            _ => format!("_llg_q{}_{slot}", self.spelling().2),
        }
    }
}

const PLACEHOLDER: &str = "__llg_pool_";
const PLACEHOLDER_END: &str = "__";

#[derive(Clone, Debug)]
struct Reservation {
    kind: Pooled,
    slot: usize,
    /// The frame's suspension count when the slot was taken.
    epoch: usize,
    held: bool,
    /// Released only explicitly, not when its statement ends.
    sticky: bool,
    /// A suspension lies between the reservation and its release.
    crossing: bool,
}

/// The pools of one frame.
#[derive(Clone, Debug, Default)]
pub(super) struct ScalarPools {
    /// Per type, which slots are held now.
    used: [Vec<bool>; POOLED.len()],
    /// Per type, how many C-local and frame-field variables were named.
    locals: [usize; POOLED.len()],
    fields: [usize; POOLED.len()],
    reservations: Vec<Reservation>,
    /// Suspensions emitted so far.
    epoch: usize,
    /// Entries of the frame's one formatter argument array, a C local.
    format_entries: usize,
}

/// The formatter argument array.
const FORMAT_ARGUMENTS: &str = "_llg_pfmt";

impl ScalarPools {
    /// Count a suspension emitted into the frame's code.
    pub(super) fn suspended(&mut self) {
        self.epoch += 1;
    }
    /// The mark that `release_since` releases back to.
    pub(super) fn mark(&self) -> usize {
        self.reservations.len()
    }
    fn reserve(&mut self, kind: Pooled, sticky: bool) -> (usize, usize) {
        let used = &mut self.used[kind.index()];
        let slot = if let Some(slot) = used.iter().position(|held| !held) {
            used[slot] = true;
            slot
        } else {
            used.push(true);
            used.len() - 1
        };
        self.reservations.push(Reservation {
            kind,
            slot,
            epoch: self.epoch,
            held: true,
            sticky,
            crossing: false,
        });
        (self.reservations.len() - 1, slot)
    }
    fn release(&mut self, id: usize) {
        let epoch = self.epoch;
        let Some(reservation) = self.reservations.get_mut(id) else {
            return;
        };
        if !reservation.held {
            return;
        }
        reservation.held = false;
        reservation.crossing = reservation.epoch != epoch;
        self.used[reservation.kind.index()][reservation.slot] = false;
    }
    pub(super) fn release_since(&mut self, mark: usize) {
        for id in mark..self.reservations.len() {
            if !self.reservations[id].sticky {
                self.release(id);
            }
        }
    }
    /// The C-local declarations of the variables `code`, the frame's final
    /// body, names, one line each: rendering a construct can be discarded
    /// after it reserved a slot, and an unnamed local would be diagnosed.
    /// Each is used once (`(void)`), as a site whose result nothing reads
    /// (an enable gate's second target) would otherwise only set it.
    pub(super) fn local_declarations(&self, code: &str) -> String {
        let format = (self.format_entries != 0).then(|| {
            (
                FORMAT_ARGUMENTS.to_owned(),
                format!("llg_fmt_arg_t {FORMAT_ARGUMENTS}[{}];", self.format_entries),
            )
        });
        let candidates = POOLED
            .into_iter()
            .flat_map(|kind| {
                (0..self.locals[kind.index()]).map(move |slot| {
                    let name = kind.local(slot);
                    let declaration = format!("{} {name} = {};", kind.c_type(), kind.zero());
                    (name, declaration)
                })
            })
            .chain(format)
            .collect::<Vec<_>>();
        if candidates.is_empty() {
            return String::new();
        }
        let names = candidates
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<HashSet<_>>();
        let named = identifier_counts(code, &names);
        let mut declarations = String::new();
        for (name, declaration) in &candidates {
            if named.contains_key(name.as_str()) {
                declarations.push_str(&format!("    {declaration} (void){name};\n"));
            }
        }
        declarations
    }
    /// The frame fields the variables named so far need: `(type, name)`.
    pub(super) fn field_declarations(&self) -> Vec<(&'static str, String)> {
        POOLED
            .into_iter()
            .flat_map(|kind| {
                (0..self.fields[kind.index()]).map(move |slot| (kind.c_type(), kind.field(slot)))
            })
            .collect()
    }
    /// Replace each placeholder of a C-stack frame's `code` with its slot's C
    /// local, counted when the slot was reserved (`Frame::reserve_cell`). Every
    /// placeholder names a reservation of these pools; one that did not would
    /// stay in the text and fail the model's C compilation.
    pub(super) fn resolve_locals<'c>(&self, code: Cow<'c, str>) -> Cow<'c, str> {
        if !code.contains(PLACEHOLDER) {
            return code;
        }
        let mut output = String::with_capacity(code.len());
        let mut copied = 0;
        for (start, _) in code.match_indices(PLACEHOLDER) {
            if start < copied {
                continue;
            }
            let Some(reservation) = placeholder_id(&code[start..])
                .and_then(|id| Some((id, self.reservations.get(id)?)))
            else {
                continue;
            };
            output.push_str(&code[copied..start]);
            let (id, reservation) = reservation;
            output.push_str(&reservation.kind.local(reservation.slot));
            copied = start + placeholder(id).len();
        }
        output.push_str(&code[copied..]);
        Cow::Owned(output)
    }
    /// Replace each coroutine placeholder in `code` with its slot's C local
    /// or frame field; a reservation still held at the end counts as
    /// crossing when a suspension followed it.
    pub(super) fn resolve(&mut self, code: &str) -> Result<String, String> {
        let epoch = self.epoch;
        let mut output = String::with_capacity(code.len());
        let mut copied = 0;
        for (start, _) in code.match_indices(PLACEHOLDER) {
            if start < copied {
                continue;
            }
            output.push_str(&code[copied..start]);
            let id = placeholder_id(&code[start..])
                .ok_or_else(|| "invalid pooled scalar placeholder".to_owned())?;
            let end = start + placeholder(id).len() - PLACEHOLDER_END.len();
            let reservation = self
                .reservations
                .get(id)
                .ok_or_else(|| format!("unknown pooled scalar {id}"))?;
            let (kind, slot) = (reservation.kind, reservation.slot);
            let crossing = if reservation.held {
                reservation.epoch != epoch
            } else {
                reservation.crossing
            };
            let name = if crossing {
                let count = &mut self.fields[kind.index()];
                *count = (*count).max(slot + 1);
                kind.field(slot)
            } else {
                let count = &mut self.locals[kind.index()];
                *count = (*count).max(slot + 1);
                kind.local(slot)
            };
            output.push_str(&name);
            copied = end + PLACEHOLDER_END.len();
        }
        output.push_str(&code[copied..]);
        Ok(output)
    }
}

fn placeholder(id: usize) -> String {
    format!("{PLACEHOLDER}{id}{PLACEHOLDER_END}")
}

/// The reservation id of the placeholder `code` starts with.
fn placeholder_id(code: &str) -> Option<usize> {
    let rest = code.strip_prefix(PLACEHOLDER)?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    rest[digits..]
        .starts_with(PLACEHOLDER_END)
        .then(|| rest[..digits].parse().ok())?
}

impl Frame<'_, '_> {
    /// A pooled scalar of type `kind` holding `init` (assigned on a line of
    /// its own), with the id `release_pooled` takes.
    pub(super) fn pooled(&mut self, kind: Pooled, init: String) -> (usize, String) {
        let (id, name) = self.reserve_pooled(kind, false);
        self.line(format!("{name} = {init};"));
        (id, name)
    }
    /// [`Self::pooled`] for a scalar the enclosing statement releases.
    pub(super) fn pooled_scalar(&mut self, kind: Pooled, init: String) -> String {
        self.pooled(kind, init).1
    }
    /// A pooled select plan that `constructor`, the destination form of a
    /// plan constructor, writes from `arguments`; the enclosing statement
    /// releases it.
    pub(super) fn pooled_plan(&mut self, constructor: &str, arguments: String) -> String {
        let (_, name) = self.reserve_pooled(Pooled::SelectPlan, false);
        self.line(format!("{constructor}(&{name}, {arguments});"));
        name
    }
    /// A scalar of type `kind` holding `init`: pooled, unless `kind` is
    /// collected and the frame a coroutine's, where it is a declaration of
    /// its own (`purpose` names it). A `sticky` reservation is released only
    /// through the returned id, never by its statement's end.
    pub(super) fn pooled_or_declared(
        &mut self,
        kind: Pooled,
        purpose: &str,
        init: String,
        sticky: bool,
    ) -> (Option<usize>, String) {
        if kind.collected() && self.layout.storage() == FrameStorage::CoFrame {
            return (None, self.declare(kind.c_type(), purpose, init));
        }
        let (id, name) = self.reserve_pooled(kind, sticky);
        self.line(format!("{name} = {init};"));
        (Some(id), name)
    }
    /// A pooled scalar of type `kind` that the caller assigns before any
    /// read, with the id `release_pooled` takes.
    pub(super) fn reserve_pooled(&mut self, kind: Pooled, sticky: bool) -> (usize, String) {
        let (id, slot) = self.pools.reserve(kind, sticky);
        let name = if self.layout.storage() == FrameStorage::CStack {
            let count = &mut self.pools.locals[kind.index()];
            *count = (*count).max(slot + 1);
            kind.local(slot)
        } else {
            placeholder(id)
        };
        (id, name)
    }
    /// A slot of type `kind` for a local's cell, held until released by id,
    /// and named by a placeholder in every frame: the frame keys facts by a
    /// cell's address (`Frame::unobserved_cells`, `Frame::two_state_cells`),
    /// which must not carry over to the next cell in the slot. A C-stack
    /// frame's placeholders become its C locals in `Frame::body`.
    pub(super) fn reserve_cell(&mut self, kind: Pooled) -> (usize, String) {
        let (id, slot) = self.pools.reserve(kind, true);
        if self.layout.storage() == FrameStorage::CStack {
            let count = &mut self.pools.locals[kind.index()];
            *count = (*count).max(slot + 1);
        }
        (id, placeholder(id))
    }
    /// Give back the slot of reservation `id` once nothing names it again.
    pub(super) fn release_pooled(&mut self, id: usize) {
        self.pools.release(id);
    }
    /// [`Self::release_pooled`] for the pooled scalar `name` names, if it
    /// is one: a condition read once, before a branch whose code may suspend,
    /// stays a C local of a coroutine.
    pub(super) fn release_scalar(&mut self, name: &str) {
        let id = placeholder_id(name).or_else(|| {
            self.pools.reservations.iter().rposition(|reservation| {
                reservation.held
                    && (reservation.kind.local(reservation.slot) == name
                        || reservation.kind.field(reservation.slot) == name)
            })
        });
        if let Some(id) = id {
            self.pools.release(id);
        }
    }
    /// The frame's formatter argument array with its first `count` entries
    /// zeroed, as a fresh array would be. Every user of it fills the entries
    /// after all arguments evaluated and passes it to the formatter at once,
    /// so no two uses overlap and no suspension lies in between: a C local
    /// in a coroutine too, off the frame that lives as long as the process.
    pub(super) fn format_arguments_array(&mut self, count: usize) -> String {
        self.pools.format_entries = self.pools.format_entries.max(count);
        self.line(format!(
            "memset({FORMAT_ARGUMENTS}, 0, sizeof({FORMAT_ARGUMENTS}[0]) * {count}u);"
        ));
        FORMAT_ARGUMENTS.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_are_reused_once_released() {
        let mut pools = ScalarPools::default();
        let (first, slot) = pools.reserve(Pooled::U32, false);
        assert_eq!(slot, 0);
        let (_, second) = pools.reserve(Pooled::U32, false);
        assert_eq!(second, 1);
        assert_eq!(pools.reserve(Pooled::I32, false).1, 0);
        pools.release(first);
        pools.release(first);
        assert_eq!(pools.reserve(Pooled::U32, false).1, 0);
        let mark = pools.mark();
        assert_eq!(pools.reserve(Pooled::U32, false).1, 2);
        pools.release_since(mark);
        assert_eq!(pools.reserve(Pooled::U32, false).1, 2);
        let mark = pools.mark();
        let (sticky, slot) = pools.reserve(Pooled::U32, true);
        assert_eq!(slot, 3);
        pools.release_since(mark);
        assert_eq!(pools.reserve(Pooled::U32, false).1, 4);
        pools.release(sticky);
        assert_eq!(pools.reserve(Pooled::U32, false).1, 3);
    }

    #[test]
    fn a_reservation_across_a_suspension_resolves_to_a_field() {
        let mut pools = ScalarPools::default();
        let (local, _) = pools.reserve(Pooled::I32, false);
        pools.release(local);
        let (crossing, _) = pools.reserve(Pooled::I32, false);
        pools.suspended();
        pools.release(crossing);
        let (open, _) = pools.reserve(Pooled::I32, false);
        pools.suspended();
        let code = format!(
            "{PLACEHOLDER}{local}__ = 1; {PLACEHOLDER}{crossing}__ = 2; {PLACEHOLDER}{open}__ = 3;"
        );
        assert_eq!(
            pools.resolve(&code).unwrap(),
            "_llg_pi32_0 = 1; _llg_qi32_0 = 2; _llg_qi32_0 = 3;"
        );
        assert_eq!(
            pools.local_declarations("_llg_pi32_0 = 1; _llg_pi32_10 = 2;"),
            "    int32_t _llg_pi32_0 = 0; (void)_llg_pi32_0;\n"
        );
        assert_eq!(pools.local_declarations("_llg_pi32_00 = 1;"), "");
        assert_eq!(
            pools.field_declarations(),
            vec![("int32_t", "_llg_qi32_0".to_owned())]
        );
    }

    #[test]
    fn an_address_taken_reservation_without_a_suspension_stays_local() {
        let mut pools = ScalarPools::default();
        let (taken, _) = pools.reserve(Pooled::I64, false);
        let code = format!("{PLACEHOLDER}{taken}__ = 0; f(&{PLACEHOLDER}{taken}__);");
        pools.release(taken);
        assert_eq!(
            pools.resolve(&code).unwrap(),
            "_llg_pi64_0 = 0; f(&_llg_pi64_0);"
        );
    }
}
