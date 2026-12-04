//! Value-scope regions: a lexical block or a call takes a value-scope mark
//! only when code emitted directly in it registers an owner.
//!
//! Whether a region registers one is known exactly once its code is emitted:
//! `Frame::line` recognizes the runtime entry points that return with an
//! owner registered (`REGISTERING_CALLS`, the contract in `llg_rt.h`). A
//! region that registered one declares its mark where it opened and ends the
//! scopes since that mark where it closes; one that registered none emits
//! neither, since every owner registered inside it belongs to a nested region
//! that ended it. A jump out of open regions ends the scopes since the mark of
//! the outermost region it leaves that has owners, which is older than every
//! owner still registered in them. Both are decided when the body is taken
//! (`Frame::resolve_regions`). The retention argument for every exit path is
//! in [evaluation](../evaluation.md#value-scope-regions).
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

/// The value-scope regions of one frame.
#[derive(Default)]
pub(super) struct Regions {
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
        let mark = self.name(purpose);
        self.regions.records.push(Region {
            mark,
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
        if !self.regions.records[id].owners {
            return;
        }
        let mark = self.regions.records[id].mark.clone();
        let (declaration, access) = self.declaration_line(
            "llg_value_scope_t*",
            &mark,
            "llg_value_scope_mark()".to_owned(),
            false,
        );
        self.regions.records[id].declaration = Some(declaration);
        self.line(format!("llg_value_scopes_end_since({access});"));
    }

    /// Record that the innermost open region registers an owner when `text`
    /// calls a registering entry point (`Frame::line`). Code outside every
    /// region belongs to the frame, whose base mark ends it.
    pub(super) fn note_owners(&mut self, text: &str) {
        if let Some(&id) = self.regions.open.last() {
            if !self.regions.records[id].owners && registers_owner(text) {
                self.regions.records[id].owners = true;
            }
        }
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
