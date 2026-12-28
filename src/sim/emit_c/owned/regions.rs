//! Value-scope regions: a lexical block or a call takes a value-scope mark only
//! when code emitted directly in it registers an owner.
//!
//! `Frame::line` recognizes the runtime entry points that return with an owner
//! registered (`REGISTERING_CALLS`, the contract in `llg_rt.h`). A region with one
//! declares its mark where it opened and ends the scopes since that mark where it
//! closes; a region with none emits neither, since every owner registered inside it
//! belongs to a nested region that ended it. A jump out of open regions ends the
//! scopes since the mark of the outermost region it leaves that has owners, which is
//! older than every owner still registered in them. Both are decided when the body is
//! taken (`Frame::resolve_regions`); the retention argument is in
//! [evaluation](../evaluation.md#value-scope-regions).
//!
//! The frame itself takes its base mark only when code anywhere in it registers an
//! owner or it opens a heap scope for its temporaries (`FrameScopes`); otherwise every
//! end of the frame's scopes (`FRAME_END`) resolves to nothing, or to the release of
//! its C-stack temporaries.
use super::*;

/// The runtime entry points that return with an owner registered on the
/// current process's (or the root's) value-scope chain (`llg_rt.h`,
/// "Registering entry points"). Each name is a prefix of every entry point
/// of its family (`llg_value_scope_begin` covers `_object` and
/// `_temporaries`). Every other runtime call ends what it registers before
/// it returns.
pub(super) const REGISTERING_CALLS: [&str; 4] = [
    "llg_value_scope_begin",
    "llg_value_scope_register",
    "llg_ref_scope_begin_owned",
    "llg_native_ref_detached_",
];

/// Whether C text `text` calls a registering entry point. A name in a
/// comment or string literal also counts: a region then keeps a mark it does
/// not need, never the reverse.
pub(super) fn registers_owner(text: &str) -> bool {
    text.match_indices("llg_").any(|(at, _)| {
        let rest = &text[at..];
        REGISTERING_CALLS.iter().any(|call| rest.starts_with(call))
    })
}

/// The line that ends every scope the frame registered since its base mark,
/// at each of the frame's exits (`Frame::end_frame_scopes`).
pub(super) const FRAME_END: &str = "llg_value_scopes_end_since(_llg_frame_base);";

/// The most temporaries a C-stack frame keeps in a C array instead of a heap
/// scope: 8 compact descriptors (192 bytes on LP64) per plain function frame,
/// of which 255 can nest (`LLG_HOST_STACK_MEASURED_BYTES` in `llg_rt.h`).
pub(super) const STACK_TEMPORARIES_MAX: usize = 8;

/// Where a frame's evaluator temporaries (`_llg_t`) live.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Temporaries {
    /// The frame uses none.
    None,
    /// Another owner's: the runtime's (member functions) or the caller's
    /// (randomize feeds, outlined runs).
    Borrowed,
    /// A zeroed C array of that many cells, released at each frame end.
    Stack(usize),
    /// A heap scope registered on the process (`llg_value_scope_begin_temporaries`).
    Heap,
}

/// How a frame opens and ends its value scopes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FrameScopes {
    /// The frame takes a base mark and ends the scopes since it at its exits.
    pub(super) base: bool,
    pub(super) temporaries: Temporaries,
}

/// The value-scope regions of one frame.
#[derive(Default)]
pub(super) struct Regions {
    /// Code emitted anywhere in the frame registers an owner.
    frame_owners: bool,
    /// The scope decision the frame's prologue took (`Frame::prologue`,
    /// `Frame::feed_prologue`); its ends follow it.
    decided: std::cell::Cell<Option<FrameScopes>>,
    /// Every region opened in the frame, by id.
    records: Vec<Region>,
    /// The ids of the open regions, the innermost last.
    open: Vec<usize>,
    /// Per exit token: the ids of the regions the jump leaves, outermost
    /// first.
    exits: Vec<Vec<usize>>,
}

impl Regions {
    /// The number of open regions: the position the next one takes.
    pub(super) fn depth(&self) -> usize {
        self.open.len()
    }
}

struct Region {
    /// The C variable of the mark, named when the region opened.
    mark: String,
    /// The pooled slot of a C-stack frame's mark, released when the region
    /// closes: a mark per block would be a C local per site at -O0.
    slot: Option<usize>,
    /// Code emitted directly in the region registers an owner.
    owners: bool,
    /// The mark's declaration line, once the region closed with owners.
    declaration: Option<String>,
}

const TOKEN: &str = "/*__llg_region_";
const MARK: &str = "mark_";
const EXIT: &str = "exit_";
const TOKEN_END: &str = "__*/\n";

impl Frame<'_, '_> {
    /// Open a region whose mark is named for `purpose`, and return its id.
    pub(super) fn open_region(&mut self, purpose: &str) -> usize {
        let id = self.regions.records.len();
        let (slot, mark) = if self.layout.storage() == FrameStorage::CStack {
            let (slot, mark) = self.reserve_cell(Pooled::Scope);
            (Some(slot), mark)
        } else {
            (None, self.name(purpose))
        };
        self.regions.records.push(Region {
            mark,
            slot,
            owners: false,
            declaration: None,
        });
        self.regions.open.push(id);
        self.code.push_str(&format!("{TOKEN}{MARK}{id}{TOKEN_END}"));
        id
    }

    /// Close region `id`, the innermost open one. With owners it declares
    /// its mark where it opened (in the layout block that is still current)
    /// and ends the scopes since it here.
    pub(super) fn close_region(&mut self, id: usize) {
        if self.regions.open.pop() != Some(id) {
            self.structural_error
                .get_or_insert_with(|| "unbalanced value-scope regions".to_owned());
            return;
        }
        if let Some(slot) = self.regions.records[id].slot {
            self.release_pooled(slot);
        }
        if !self.regions.records[id].owners {
            return;
        }
        let mark = self.regions.records[id].mark.clone();
        let (declaration, access) = if self.regions.records[id].slot.is_some() {
            (format!("{mark} = llg_value_scope_mark();"), mark)
        } else {
            self.declaration_line(
                "llg_value_scope_t*",
                &mark,
                "llg_value_scope_mark()".to_owned(),
                false,
            )
        };
        self.regions.records[id].declaration = Some(declaration);
        self.line(format!("llg_value_scopes_end_since({access});"));
    }

    /// Record that the frame and its innermost open region register an owner
    /// when `text` calls a registering entry point (`Frame::line`). Code
    /// outside every region belongs to the frame, whose base mark ends it.
    pub(super) fn note_owners(&mut self, text: &str) {
        let region = self.regions.open.last().copied();
        let known =
            self.regions.frame_owners && region.is_none_or(|id| self.regions.records[id].owners);
        if known || !registers_owner(text) {
            return;
        }
        self.regions.frame_owners = true;
        if let Some(id) = region {
            self.regions.records[id].owners = true;
        }
    }

    /// Whether code emitted so far anywhere in the frame registers an owner.
    pub(super) fn registers_owners(&self) -> bool {
        self.regions.frame_owners
    }

    /// End the frame's scopes here (`FRAME_END`), as its prologue decided.
    pub(super) fn end_frame_scopes(&mut self) {
        self.line(FRAME_END);
    }

    /// Record the scope decision of the frame's prologue for its ends.
    pub(super) fn decide_frame_scopes(&self, scopes: FrameScopes) {
        self.regions.decided.set(Some(scopes));
    }

    /// `code` with each frame end resolved as the prologue decided (or would
    /// decide, `Frame::frame_scopes`): the release of C-stack temporaries
    /// and, with a base mark, the end of the scopes since it.
    pub(super) fn resolve_frame_ends<'c>(&self, code: Cow<'c, str>) -> Cow<'c, str> {
        let scopes = self
            .regions
            .decided
            .get()
            .unwrap_or_else(|| self.frame_scopes());
        let release = match scopes.temporaries {
            Temporaries::Stack(count) => Some(count),
            _ => None,
        };
        if scopes.base && release.is_none() {
            return code;
        }
        let line = format!("    {FRAME_END}\n");
        if !code.contains(&line) {
            return code;
        }
        let mut replacement = String::new();
        if let Some(count) = release {
            replacement.push_str(&format!("    sv4_destroy_array(_llg_t, {count});\n"));
        }
        if scopes.base {
            replacement.push_str(&line);
        }
        Cow::Owned(code.replace(&line, &replacement))
    }

    /// Before a jump that leaves the open regions from position `first` on:
    /// end the scopes since the mark of the outermost of them with owners,
    /// or nothing when none has any (`resolve_regions`).
    pub(super) fn exit_regions(&mut self, first: usize) {
        let Some(left) = self
            .regions
            .open
            .get(first..)
            .filter(|left| !left.is_empty())
        else {
            return;
        };
        let left = left.to_vec();
        let index = self.regions.exits.len();
        self.regions.exits.push(left);
        self.code
            .push_str(&format!("{TOKEN}{EXIT}{index}{TOKEN_END}"));
    }

    /// Whether a region is still open (a body taken this way is incomplete).
    pub(super) fn regions_open(&self) -> bool {
        !self.regions.open.is_empty()
    }

    /// `code` with each region token replaced: a region's start by its mark's
    /// declaration when it has owners, an exit by the end of the scopes since
    /// the mark of the outermost region it leaves that has owners; otherwise
    /// by nothing. Tokens are whole lines that only `open_region` and
    /// `exit_regions` write.
    pub(super) fn resolve_regions<'c>(&self, code: &'c str) -> Cow<'c, str> {
        if self.regions.records.is_empty() {
            return Cow::Borrowed(code);
        }
        let mut output = String::with_capacity(code.len());
        let mut copied = 0;
        for (start, _) in code.match_indices(TOKEN) {
            if start < copied {
                continue;
            }
            let rest = start + TOKEN.len();
            let (exit, digits) = if code[rest..].starts_with(MARK) {
                (false, rest + MARK.len())
            } else if code[rest..].starts_with(EXIT) {
                (true, rest + EXIT.len())
            } else {
                continue;
            };
            let Some((index, end)) = marker_index(code, digits, TOKEN_END) else {
                continue;
            };
            output.push_str(&code[copied..start]);
            copied = end;
            let line = if exit {
                self.regions
                    .exits
                    .get(index)
                    .and_then(|left| {
                        left.iter()
                            .map(|id| &self.regions.records[*id])
                            .find(|region| region.declaration.is_some())
                    })
                    .map(|region| format!("llg_value_scopes_end_since({});", region.mark))
            } else {
                self.regions
                    .records
                    .get(index)
                    .and_then(|region| region.declaration.clone())
            };
            if let Some(line) = line {
                output.push_str("    ");
                output.push_str(&line);
                output.push('\n');
            }
        }
        output.push_str(&code[copied..]);
        Cow::Owned(output)
    }
}
