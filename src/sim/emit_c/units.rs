//! Model units: a large model text as several C translation units.
//!
//! A compiler optimizes one translation unit on one CPU in time that grows
//! faster than the unit, so [`split`] cuts a model whose function text
//! exceeds [`unit_bytes`] into `model.h` and units `model.c`, `model_<k>.c`
//! that build in parallel. Smaller models stay one `model.c`, unchanged.
//!
//! Contract:
//! - Only top-level emitter items are read: directives, declarations ending
//!   in `;` and function definitions; comments travel with the next item.
//!   Text outside that grammar, or header text naming a model symbol, keeps
//!   one unit. A top-level `#if` group of directives and types is header
//!   text; any other group stays in `model.c` with every function naming it.
//! - An object one function alone names moves with it. Single-caller
//!   functions up to [`AFFINITY_BYTES`] join their caller so inlining
//!   survives; the rest is balanced largest first. The other objects are the
//!   model's data: after the functions, it fills the units in order up to an
//!   even share, so each unit holds a consecutive run of it and the units
//!   link in source order. Objects with several declarations or naming what
//!   must stay in `model.c` stay there. The partition depends only on the
//!   text, never on the build machine.
//! - A symbol named across units becomes `LLG_INTERNAL` (hidden, so access
//!   stays direct) and is declared in each naming unit. Constant data that
//!   takes no address ([`VALUE_TYPES`]) and `static inline` helpers naming
//!   only such data are copied into the header so every unit can fold them;
//!   such data that one unit alone names is defined in that unit instead.
//!   Other `inline` functions stay with their users, since an exported copy
//!   would not be an external definition.
//! - Every object a unit defines, but constant data, is `LLG_ORDERED`, so
//!   link-time optimization keeps the model's data in source order (the
//!   build links split models with LTO by default).
//! - Every unit repeats the leading markers ([`model_header`]) and the build
//!   reads DPI-C markers from all model sources ([`is_model_source`]).

use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// Function text per unit. Smaller units repeat the header and declarations
/// for little gain. `LLG_MODEL_UNIT_BYTES` overrides it (`unlimited`: one
/// unit).
pub(crate) const DEFAULT_UNIT_BYTES: usize = 512 * 1024;

/// Bounds how often the header is compiled.
pub(crate) const MAX_UNITS: usize = 32;

/// Object bytes that cost the compiler as much as one byte of function text.
const OBJECT_BYTES_PER_BYTE: usize = 16;

/// Largest single-caller function kept with its caller; larger ones are not
/// inlined at `-O3` anyway and compile better in parallel.
const AFFINITY_BYTES: usize = 16 * 1024;

/// The shared header of a split model.
pub(crate) const HEADER_NAME: &str = "model.h";

/// Base types of constant data the header may copy.
const VALUE_TYPES: &[&str] = &[
    "sv4_t", "char", "double", "float", "int", "unsigned", "size_t", "int8_t", "int16_t",
    "int32_t", "int64_t", "uint8_t", "uint16_t", "uint32_t", "uint64_t",
];

/// Attribute macros of `rt/llg_compiler.h`, never a declared name.
pub(crate) const ATTRIBUTE_MACROS: &[&str] = &[
    "LLG_COLD",
    "LLG_HOT",
    "LLG_INTERNAL",
    "LLG_MAYBE_UNUSED",
    "LLG_MODEL_EXPORT",
    "LLG_MODEL_SHARED",
    "LLG_NOINLINE",
    "LLG_ORDERED",
    "LLG_OUTLYING",
    "LLG_WARM",
];

const ATTRIBUTE_KEYWORDS: &[&str] = &["__attribute__", "__declspec", "_Alignas", "__asm__"];

const C_KEYWORDS: &[&str] = &[
    "auto",
    "break",
    "case",
    "char",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extern",
    "float",
    "for",
    "goto",
    "if",
    "inline",
    "int",
    "long",
    "register",
    "restrict",
    "return",
    "short",
    "signed",
    "sizeof",
    "static",
    "struct",
    "switch",
    "typedef",
    "union",
    "unsigned",
    "void",
    "volatile",
    "while",
    "_Bool",
    "_Complex",
    "_Static_assert",
    "_Thread_local",
    "_Noreturn",
];

/// Whether the generated file `name` is model C (a unit or `model.h`), not
/// the symbol map.
pub(crate) fn is_model_source(name: &str) -> bool {
    name.ends_with(".c") || name == HEADER_NAME
}

/// The unit size from `LLG_MODEL_UNIT_BYTES`, or [`DEFAULT_UNIT_BYTES`].
pub(crate) fn unit_bytes() -> Result<usize, String> {
    match std::env::var("LLG_MODEL_UNIT_BYTES") {
        Err(std::env::VarError::NotPresent) => Ok(DEFAULT_UNIT_BYTES),
        Ok(value) if value == "unlimited" => Ok(usize::MAX),
        Ok(value) => value
            .parse::<usize>()
            .ok()
            .filter(|bytes| *bytes > 0)
            .ok_or_else(|| {
                "LLG_MODEL_UNIT_BYTES must be a positive integer or unlimited".to_owned()
            }),
        Err(error) => Err(format!("LLG_MODEL_UNIT_BYTES: {error}")),
    }
}

/// The leading comment and `#define` lines of a model text: the markers the
/// build reads, which every unit repeats.
pub(crate) fn model_header(text: &str) -> &str {
    let mut end = 0;
    for line in text.split_inclusive('\n') {
        if !(line.starts_with("//") || line.starts_with("#define ")) {
            break;
        }
        end += line.len();
    }
    &text[..end]
}

/// `model.h`, `model.c` and `model_<k>.c` of `text`, or `None` when it stays
/// the one `model.c` (no copy is made).
pub(crate) fn split(
    text: &str,
    unit_bytes: usize,
) -> Result<Option<Vec<(String, String)>>, String> {
    if unit_bytes == usize::MAX || text.len() <= unit_bytes {
        return Ok(None);
    }
    Ok(Plan::new(text, unit_bytes)?.map(|plan| plan.render()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TokenKind {
    Ident,
    Number,
    Literal,
    Punct,
    Directive,
}

#[derive(Clone, Copy, Debug)]
struct Token {
    start: u32,
    end: u32,
    kind: TokenKind,
}

impl Token {
    fn range(self) -> Range<usize> {
        self.start as usize..self.end as usize
    }
}

fn is_ident_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// C tokens without comments; a directive is one token to the end of its
/// logical line.
fn lex(text: &[u8]) -> Vec<Token> {
    let mut tokens = Vec::with_capacity(text.len() / 6);
    let n = text.len();
    let mut at = 0;
    let mut line_start = true;
    while at < n {
        let byte = text[at];
        let start = at;
        let kind = match byte {
            b'\n' => {
                line_start = true;
                at += 1;
                continue;
            }
            b' ' | b'\t' | b'\r' | 0x0b | 0x0c => {
                at += 1;
                continue;
            }
            b'/' if text.get(at + 1) == Some(&b'/') => {
                while at < n && text[at] != b'\n' {
                    at += 1;
                }
                continue;
            }
            b'/' if text.get(at + 1) == Some(&b'*') => {
                at += 2;
                while at < n && !(text[at] == b'*' && text.get(at + 1) == Some(&b'/')) {
                    at += 1;
                }
                at = (at + 2).min(n);
                continue;
            }
            b'#' if line_start => {
                while at < n && text[at] != b'\n' {
                    if text[at] == b'\\' && text.get(at + 1) == Some(&b'\n') {
                        at += 1;
                    }
                    at += 1;
                }
                TokenKind::Directive
            }
            b'"' | b'\'' => {
                at += 1;
                while at < n && text[at] != byte && text[at] != b'\n' {
                    if text[at] == b'\\' {
                        at += 1;
                    }
                    at += 1;
                }
                at = (at + 1).min(n);
                TokenKind::Literal
            }
            _ if is_ident_start(byte) => {
                while at < n && is_ident_byte(text[at]) {
                    at += 1;
                }
                TokenKind::Ident
            }
            _ if byte.is_ascii_digit()
                || (byte == b'.' && text.get(at + 1).is_some_and(u8::is_ascii_digit)) =>
            {
                at += 1;
                while at < n {
                    let next = text[at];
                    let exponent_sign = matches!(next, b'+' | b'-')
                        && matches!(text[at - 1], b'e' | b'E' | b'p' | b'P');
                    if exponent_sign || is_ident_byte(next) || next == b'.' {
                        at += 1;
                    } else {
                        break;
                    }
                }
                TokenKind::Number
            }
            _ => {
                at += 1;
                let next = text.get(at).copied();
                if matches!(byte, b'<' | b'>') && next == Some(byte) {
                    at += 1;
                    if text.get(at) == Some(&b'=') {
                        at += 1;
                    }
                } else if (next == Some(b'=')
                    && matches!(
                        byte,
                        b'=' | b'!'
                            | b'<'
                            | b'>'
                            | b'+'
                            | b'-'
                            | b'*'
                            | b'/'
                            | b'%'
                            | b'&'
                            | b'|'
                            | b'^'
                    ))
                    || matches!(
                        (byte, next),
                        (b'&', Some(b'&'))
                            | (b'|', Some(b'|'))
                            | (b'-', Some(b'>'))
                            | (b'+', Some(b'+'))
                            | (b'-', Some(b'-'))
                    )
                {
                    at += 1;
                }
                TokenKind::Punct
            }
        };
        line_start = false;
        tokens.push(Token {
            start: start as u32,
            end: at as u32,
            kind,
        });
    }
    tokens
}

fn directive_identifiers(directive: &str) -> impl Iterator<Item = &str> {
    let body = directive.trim_start_matches('#').trim_start();
    let body = body.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    body.split(|c: char| !is_ident_byte(c as u8) || !c.is_ascii())
        .filter(|word| {
            word.as_bytes()
                .first()
                .is_some_and(|byte| is_ident_start(*byte))
        })
}

type Sym = u32;

#[derive(Debug)]
enum ItemKind {
    Directive {
        defines: Option<Sym>,
    },
    /// A typedef, static assertion, tag definition or macro invocation.
    Type,
    Prototype {
        name: Sym,
        storage: Option<usize>,
    },
    /// An `extern` declaration of something outside the model.
    Foreign,
    Object {
        declarators: Vec<Declarator>,
        storage: Option<usize>,
        specifiers: Range<usize>,
        /// Its type is complete, so another unit can declare it.
        exportable: bool,
        /// Constant data that takes no address ([`VALUE_TYPES`]).
        value: bool,
    },
    Function {
        name: Sym,
        storage: Option<usize>,
        head: Range<usize>,
        /// An exported `inline` copy would not be an external definition
        /// (C11 6.7.4).
        inline: bool,
    },
}

#[derive(Debug)]
struct Declarator {
    name: Sym,
    tokens: Range<usize>,
}

#[derive(Debug)]
struct Item {
    /// Includes the white space and comments before it.
    text: Range<usize>,
    tokens: Range<usize>,
    kind: ItemKind,
    group: Option<usize>,
}

impl Item {
    fn names(&self) -> Vec<Sym> {
        match &self.kind {
            ItemKind::Prototype { name, .. } | ItemKind::Function { name, .. } => vec![*name],
            ItemKind::Object { declarators, .. } => declarators
                .iter()
                .map(|declarator| declarator.name)
                .collect(),
            _ => Vec::new(),
        }
    }

    fn is_function(&self) -> bool {
        matches!(self.kind, ItemKind::Function { .. })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Header,
    Unit(usize),
}

#[derive(Default)]
struct References {
    names: Vec<Sym>,
    calls: Vec<Sym>,
}

struct Plan<'t> {
    text: &'t str,
    tokens: Vec<Token>,
    items: Vec<Item>,
    interner: HashMap<&'t str, Sym>,
    places: Vec<Place>,
    exported: Vec<bool>,
    /// Constant data the header may copy ([`Plan::value_constants`]).
    constants: Vec<bool>,
    function_of: HashMap<Sym, usize>,
    /// Items declaring each object, its definition last.
    objects_of: HashMap<Sym, Vec<usize>>,
    units: usize,
    leading: usize,
}

impl<'t> Plan<'t> {
    fn new(text: &'t str, unit_bytes: usize) -> Result<Option<Self>, String> {
        if u32::try_from(text.len()).is_err() {
            return Err(format!(
                "model text of {} bytes exceeds the 4 GiB that model units address",
                text.len()
            ));
        }
        let tokens = lex(text.as_bytes());
        let mut interner = HashMap::new();
        let items = Parser {
            text,
            tokens: &tokens,
            interner: &mut interner,
        }
        .items();
        let Some(items) = items else {
            return Ok(None);
        };
        let mut plan = Plan {
            text,
            tokens,
            items,
            interner,
            places: Vec::new(),
            exported: Vec::new(),
            constants: Vec::new(),
            function_of: HashMap::new(),
            objects_of: HashMap::new(),
            units: 1,
            leading: model_header(text).len(),
        };
        Ok(plan.partition(unit_bytes).then_some(plan))
    }

    fn spelling(&self, index: usize) -> &'t str {
        &self.text[self.tokens[index].range()]
    }

    fn sym(&self, name: &str) -> Option<Sym> {
        self.interner.get(name).copied()
    }

    fn symbols(&self) -> usize {
        self.interner.len()
    }

    fn is_model_symbol(&self, sym: Sym) -> bool {
        self.function_of.contains_key(&sym) || self.objects_of.contains_key(&sym)
    }

    /// Model symbols each item names besides its own, and the model
    /// functions it calls.
    fn references(&self) -> Vec<References> {
        self.items
            .iter()
            .map(|item| {
                let own = item.names();
                let mut references = References::default();
                for index in item.tokens.clone() {
                    let token = self.tokens[index];
                    match token.kind {
                        TokenKind::Ident => {
                            let Some(sym) = self.sym(self.spelling(index)) else {
                                continue;
                            };
                            if !self.is_model_symbol(sym) || own.contains(&sym) {
                                continue;
                            }
                            references.names.push(sym);
                            if self.function_of.contains_key(&sym)
                                && index + 1 < item.tokens.end
                                && self.spelling(index + 1) == "("
                            {
                                references.calls.push(sym);
                            }
                        }
                        TokenKind::Directive => {
                            for name in directive_identifiers(self.spelling(index)) {
                                if let Some(sym) = self.sym(name) {
                                    if self.is_model_symbol(sym) {
                                        references.names.push(sym);
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
                references.names.sort_unstable();
                references.names.dedup();
                references.calls.sort_unstable();
                references.calls.dedup();
                references
            })
            .collect()
    }

    /// `false` keeps the model in one unit.
    fn partition(&mut self, unit_bytes: usize) -> bool {
        for (index, item) in self.items.iter().enumerate() {
            match &item.kind {
                ItemKind::Function { name, .. } => {
                    if self.function_of.insert(*name, index).is_some() {
                        return false;
                    }
                }
                ItemKind::Object { declarators, .. } => {
                    for declarator in declarators {
                        self.objects_of
                            .entry(declarator.name)
                            .or_default()
                            .push(index);
                    }
                }
                _ => {}
            }
        }
        if self
            .function_of
            .keys()
            .any(|sym| self.objects_of.contains_key(sym))
        {
            return false;
        }
        let references = self.references();
        let header_groups = self.header_groups(&references);
        let kept = |item: &Item| item.group.is_some_and(|group| !header_groups[group]);
        // Names that keep every function using them in `model.c`.
        let mut pinned = vec![false; self.symbols()];
        for (index, item) in self.items.iter().enumerate() {
            let names = &references[index].names;
            if kept(item) {
                for sym in item.names() {
                    pinned[sym as usize] = true;
                }
                if let ItemKind::Directive { defines: Some(sym) } = item.kind {
                    pinned[sym as usize] = true;
                }
                continue;
            }
            match &item.kind {
                // Header text precedes every declaration of a model symbol.
                ItemKind::Type | ItemKind::Foreign if !names.is_empty() => return false,
                ItemKind::Prototype { name, .. }
                    if !self.function_of.contains_key(name) && !names.is_empty() =>
                {
                    return false;
                }
                ItemKind::Directive { defines } if !names.is_empty() => match defines {
                    Some(sym) => pinned[*sym as usize] = true,
                    None => return false,
                },
                ItemKind::Object {
                    exportable: false,
                    declarators,
                    ..
                } => {
                    for declarator in declarators {
                        pinned[declarator.name as usize] = true;
                    }
                }
                _ => {}
            }
        }
        let value = self.value_constants(&references);
        let header_functions = self.header_functions(&references, &value);
        for (index, item) in self.items.iter().enumerate() {
            if let ItemKind::Function {
                name, inline: true, ..
            } = item.kind
            {
                if !header_functions[index] {
                    pinned[name as usize] = true;
                }
            }
        }
        let uses_pinned = |index: usize| {
            self.items[index].tokens.clone().any(|token| {
                self.tokens[token].kind == TokenKind::Ident
                    && self
                        .sym(self.spelling(token))
                        .is_some_and(|sym| pinned[sym as usize])
            })
        };
        let movable = (0..self.items.len())
            .map(|index| {
                let item = &self.items[index];
                item.is_function()
                    && item.group.is_none()
                    && !header_functions[index]
                    && !uses_pinned(index)
            })
            .collect::<Vec<_>>();
        let mut callers = HashMap::<Sym, Vec<usize>>::new();
        for (index, item) in self.items.iter().enumerate() {
            if item.is_function() {
                for &callee in &references[index].calls {
                    callers.entry(callee).or_default().push(index);
                }
            }
        }
        let mut parent = (0..self.items.len()).collect::<Vec<_>>();
        fn root(parent: &mut [usize], mut at: usize) -> usize {
            while parent[at] != at {
                parent[at] = parent[parent[at]];
                at = parent[at];
            }
            at
        }
        for (index, item) in self.items.iter().enumerate() {
            let ItemKind::Function { name, .. } = item.kind else {
                continue;
            };
            if let Some(&[caller]) = callers.get(&name).map(Vec::as_slice) {
                if caller != index
                    && movable[index]
                    && movable[caller]
                    && item.text.len() <= AFFINITY_BYTES
                {
                    let (a, b) = (root(&mut parent, index), root(&mut parent, caller));
                    if a != b {
                        parent[a.max(b)] = a.min(b);
                    }
                }
            }
        }
        let mut namers = HashMap::<Sym, Vec<usize>>::new();
        for (index, references) in references.iter().enumerate() {
            for &sym in &references.names {
                namers.entry(sym).or_default().push(index);
            }
        }
        let owners = self
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let ItemKind::Object {
                    declarators,
                    storage: Some(_),
                    ..
                } = &item.kind
                else {
                    return None;
                };
                if item.group.is_some() || value[index] {
                    return None;
                }
                let mut owner = None;
                for declarator in declarators {
                    if self.objects_of[&declarator.name].len() != 1 {
                        return None;
                    }
                    let Some(&[only]) = namers.get(&declarator.name).map(Vec::as_slice) else {
                        return None;
                    };
                    if !movable[only] || owner.is_some_and(|owner| owner != only) {
                        return None;
                    }
                    owner = Some(only);
                }
                owner
            })
            .collect::<Vec<_>>();
        // Objects no single function owns, free to live in any unit: the
        // model's data is not bound to `model.c`.
        let data = (0..self.items.len())
            .map(|index| {
                let item = &self.items[index];
                let ItemKind::Object { declarators, .. } = &item.kind else {
                    return false;
                };
                item.group.is_none()
                    && !value[index]
                    && owners[index].is_none()
                    && !uses_pinned(index)
                    && declarators
                        .iter()
                        .all(|declarator| self.objects_of[&declarator.name].len() == 1)
            })
            .collect::<Vec<_>>();
        let mut base = 0usize;
        let mut spread = 0usize;
        let mut data_items = 0usize;
        let mut clusters = HashMap::<usize, usize>::new();
        for (index, item) in self.items.iter().enumerate() {
            let bytes = item.text.len();
            match item.kind {
                ItemKind::Function { .. } if movable[index] => {
                    *clusters.entry(root(&mut parent, index)).or_default() += bytes;
                }
                ItemKind::Function { .. } if !header_functions[index] => base += bytes,
                ItemKind::Object { .. } if data[index] => {
                    spread += bytes / OBJECT_BYTES_PER_BYTE;
                    data_items += 1;
                }
                ItemKind::Object { .. } if owners[index].is_none() && !value[index] => {
                    base += bytes / OBJECT_BYTES_PER_BYTE
                }
                _ => {}
            }
        }
        let work = clusters.values().sum::<usize>();
        let units = (base + work + spread)
            .div_ceil(unit_bytes)
            .clamp(1, MAX_UNITS)
            .min(clusters.len() + data_items + 1);
        if units < 2 || clusters.len() + data_items == 0 {
            return false;
        }
        let mut order = clusters.into_iter().collect::<Vec<_>>();
        order.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let mut load = vec![0usize; units];
        load[0] = base;
        let mut unit_of_cluster = HashMap::new();
        for (cluster, bytes) in order {
            let unit = (0..units)
                .min_by_key(|unit| (load[*unit], *unit))
                .unwrap_or(0);
            load[unit] += bytes;
            unit_of_cluster.insert(cluster, unit);
        }
        // Data fills the units in order up to an even share, so the units
        // hold consecutive runs of it and link in source order.
        let share = (load.iter().sum::<usize>() + spread).div_ceil(units);
        let mut unit_of_data = vec![0usize; self.items.len()];
        let mut filling = 0;
        for (index, item) in self.items.iter().enumerate() {
            if !data[index] {
                continue;
            }
            while filling + 1 < units && load[filling] >= share {
                filling += 1;
            }
            load[filling] += item.text.len() / OBJECT_BYTES_PER_BYTE;
            unit_of_data[index] = filling;
        }
        let mut places = Vec::with_capacity(self.items.len());
        for (index, item) in self.items.iter().enumerate() {
            places.push(match &item.kind {
                _ if kept(item) => Place::Unit(0),
                ItemKind::Directive { defines } => match defines {
                    Some(sym) if pinned[*sym as usize] => Place::Unit(0),
                    _ => Place::Header,
                },
                ItemKind::Type | ItemKind::Foreign => Place::Header,
                ItemKind::Prototype { .. } => Place::Header,
                ItemKind::Object { .. } if value[index] => Place::Header,
                ItemKind::Object { .. } if data[index] => Place::Unit(unit_of_data[index]),
                ItemKind::Object { .. } => Place::Unit(0),
                ItemKind::Function { .. } if movable[index] => {
                    Place::Unit(unit_of_cluster[&root(&mut parent, index)])
                }
                ItemKind::Function { .. } if header_functions[index] => Place::Header,
                ItemKind::Function { .. } => Place::Unit(0),
            });
        }
        for (index, owner) in owners.iter().enumerate() {
            if let Some(owner) = owner {
                places[index] = places[*owner];
            }
        }
        // Prototypes follow their definitions so a DPI-C export marker
        // before one stays in a `.c` file.
        for (index, item) in self.items.iter().enumerate() {
            if let ItemKind::Prototype { name, .. } = item.kind {
                if let Some(&definition) = self.function_of.get(&name) {
                    places[index] = places[definition];
                }
            }
        }
        // Copied constant data that only one unit names is defined in that
        // unit, so the other units do not parse it. Users follow their data
        // in the text, so the last item is placed first.
        for index in (0..self.items.len()).rev() {
            if !matches!(self.items[index].kind, ItemKind::Object { .. }) || !value[index] {
                continue;
            }
            let names = self.items[index].names();
            let mut users = names
                .iter()
                .filter_map(|sym| namers.get(sym))
                .flatten()
                .map(|user| places[*user]);
            if let Some(Place::Unit(unit)) = users.next() {
                if users.all(|place| place == Place::Unit(unit)) {
                    places[index] = Place::Unit(unit);
                }
            }
        }
        // A large object can fill a share alone and leave later units empty.
        let mut used = vec![false; units];
        for place in &places {
            if let Place::Unit(unit) = place {
                used[*unit] = true;
            }
        }
        let mut renumbered = vec![0usize; units];
        let mut filled = 0;
        for (number, used) in renumbered.iter_mut().zip(used) {
            *number = filled;
            filled += usize::from(used);
        }
        if filled < 2 {
            return false;
        }
        for place in &mut places {
            if let Place::Unit(unit) = place {
                *unit = renumbered[*unit];
            }
        }
        let units = filled;
        let home = |sym: Sym, places: &[Place]| -> Option<Place> {
            self.function_of
                .get(&sym)
                .or_else(|| self.objects_of.get(&sym).and_then(|items| items.last()))
                .map(|index| places[*index])
        };
        let mut exported = vec![false; self.symbols()];
        for (index, references) in references.iter().enumerate() {
            let Place::Unit(user) = places[index] else {
                continue;
            };
            for &sym in &references.names {
                if let Some(Place::Unit(defining)) = home(sym, &places) {
                    if defining != user {
                        exported[sym as usize] = true;
                    }
                }
            }
        }
        self.places = places;
        self.exported = exported;
        self.constants = value;
        self.units = units;
        true
    }

    /// `static inline` functions naming only copied constants or each other.
    fn header_functions(&self, references: &[References], value: &[bool]) -> Vec<bool> {
        let mut header = self
            .items
            .iter()
            .map(|item| {
                item.group.is_none()
                    && matches!(
                        item.kind,
                        ItemKind::Function {
                            inline: true,
                            storage: Some(_),
                            ..
                        }
                    )
            })
            .collect::<Vec<_>>();
        loop {
            let mut changed = false;
            for index in 0..self.items.len() {
                if !header[index] {
                    continue;
                }
                let copied =
                    references[index]
                        .names
                        .iter()
                        .all(|sym| match self.function_of.get(sym) {
                            Some(function) => header[*function],
                            None => self.objects_of[sym].iter().all(|item| value[*item]),
                        });
                if !copied {
                    header[index] = false;
                    changed = true;
                }
            }
            if !changed {
                return header;
            }
        }
    }

    /// Per top-level group: only directives and types naming no model symbol.
    fn header_groups(&self, references: &[References]) -> Vec<bool> {
        let count = self
            .items
            .iter()
            .filter_map(|item| item.group)
            .max()
            .map_or(0, |last| last + 1);
        let mut header = vec![true; count];
        for (index, item) in self.items.iter().enumerate() {
            if let Some(group) = item.group {
                header[group] &= matches!(item.kind, ItemKind::Directive { .. } | ItemKind::Type)
                    && references[index].names.is_empty();
            }
        }
        header
    }

    /// Constant data naming only such data, so the header may copy it.
    fn value_constants(&self, references: &[References]) -> Vec<bool> {
        let mut value = self
            .items
            .iter()
            .map(|item| {
                item.group.is_none() && matches!(item.kind, ItemKind::Object { value: true, .. })
            })
            .collect::<Vec<_>>();
        loop {
            let mut changed = false;
            for index in 0..self.items.len() {
                if !value[index] {
                    continue;
                }
                let names_plain_data = references[index].names.iter().all(|sym| {
                    self.objects_of
                        .get(sym)
                        .is_some_and(|items| items.iter().all(|item| value[*item]))
                });
                let whole = self.items[index]
                    .names()
                    .iter()
                    .all(|sym| self.objects_of[sym].iter().all(|item| value[*item]));
                if !names_plain_data || !whole {
                    value[index] = false;
                    changed = true;
                }
            }
            if !changed {
                return value;
            }
        }
    }

    fn render(&self) -> Vec<(String, String)> {
        let text = self.text;
        let leading = &text[..self.leading];
        let mut header = String::with_capacity(text.len() / 8);
        let mut units = (0..self.units)
            .map(|unit| {
                let mut out = String::with_capacity(text.len() / self.units + leading.len());
                out.push_str(leading);
                out.push_str(&format!(
                    "// model unit {} of {}\n#include \"{HEADER_NAME}\"\n",
                    unit + 1,
                    self.units
                ));
                out
            })
            .collect::<Vec<_>>();
        let mut declared = vec![Vec::<(usize, Sym)>::new(); self.units];
        let mut seen = vec![HashSet::<Sym>::new(); self.units];
        for (index, item) in self.items.iter().enumerate() {
            let Place::Unit(unit) = self.places[index] else {
                continue;
            };
            let mut add = |sym: Sym| {
                if self.exported[sym as usize] && seen[unit].insert(sym) {
                    let definition = self.definition(sym);
                    if self.places[definition] != Place::Unit(unit) {
                        declared[unit].push((definition, sym));
                    }
                }
            };
            for token in item.tokens.clone() {
                match self.tokens[token].kind {
                    TokenKind::Ident => {
                        if let Some(sym) = self.sym(self.spelling(token)) {
                            add(sym);
                        }
                    }
                    TokenKind::Directive => {
                        for name in directive_identifiers(self.spelling(token)) {
                            if let Some(sym) = self.sym(name) {
                                add(sym);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        for (unit, mut symbols) in declared.into_iter().enumerate() {
            symbols.sort_unstable();
            for (_, sym) in symbols {
                units[unit].push_str(&self.declaration(sym));
                units[unit].push('\n');
            }
        }
        for (index, item) in self.items.iter().enumerate() {
            match self.places[index] {
                Place::Header => {
                    let start = item.text.start.max(self.leading);
                    if start < item.text.end {
                        header.push_str(&text[start..item.text.end]);
                    }
                }
                Place::Unit(unit) => {
                    let out = &mut units[unit];
                    let mut at = item.text.start;
                    // Constant data keeps its text: its order does not matter.
                    if matches!(item.kind, ItemKind::Object { .. }) && !self.constants[index] {
                        let first = self.tokens[item.tokens.start].start as usize;
                        out.push_str(&text[at..first]);
                        out.push_str("LLG_ORDERED ");
                        at = first;
                    }
                    match self.exported_storage(item) {
                        Some(keyword) => {
                            let keyword = self.tokens[keyword].range();
                            out.push_str(&text[at..keyword.start]);
                            out.push_str("LLG_INTERNAL");
                            out.push_str(&text[keyword.end..item.text.end]);
                        }
                        None if self.exported_external_object(item) => {
                            let first = self.tokens[item.tokens.start].start as usize;
                            out.push_str(&text[at..first]);
                            out.push_str("LLG_INTERNAL ");
                            out.push_str(&text[first..item.text.end]);
                        }
                        None => out.push_str(&text[at..item.text.end]),
                    }
                }
            }
        }
        let tail = self.items.last().map_or(0, |item| item.text.end);
        header.push_str(&text[tail.max(self.leading)..]);
        for source in std::iter::once(&mut header).chain(units.iter_mut()) {
            if !source.ends_with('\n') {
                source.push('\n');
            }
        }
        let mut files = Vec::with_capacity(self.units + 1);
        files.push((HEADER_NAME.to_owned(), header));
        for (unit, source) in units.into_iter().enumerate() {
            let name = if unit == 0 {
                "model.c".to_owned()
            } else {
                format!("model_{unit}.c")
            };
            files.push((name, source));
        }
        files
    }

    /// An object without `static` that another unit names: hidden like the
    /// `static` ones, so no unit reaches it through the GOT (AArch64 PIE
    /// code loads the address of every other external object from there,
    /// one dynamic relocation each).
    fn exported_external_object(&self, item: &Item) -> bool {
        matches!(&item.kind, ItemKind::Object { storage: None, declarators, .. }
            if declarators.iter().any(|declarator| self.exported[declarator.name as usize]))
    }

    fn exported_storage(&self, item: &Item) -> Option<usize> {
        match &item.kind {
            ItemKind::Object {
                storage: Some(at),
                declarators,
                ..
            } if declarators
                .iter()
                .any(|declarator| self.exported[declarator.name as usize]) =>
            {
                Some(*at)
            }
            ItemKind::Function {
                storage: Some(at),
                name,
                ..
            }
            | ItemKind::Prototype {
                storage: Some(at),
                name,
            } if self.exported[*name as usize] => Some(*at),
            _ => None,
        }
    }

    fn definition(&self, sym: Sym) -> usize {
        self.function_of
            .get(&sym)
            .copied()
            .or_else(|| {
                self.objects_of
                    .get(&sym)
                    .and_then(|items| items.last().copied())
            })
            .unwrap_or(usize::MAX)
    }

    fn slice(&self, range: Range<usize>, storage: Option<usize>) -> String {
        if range.is_empty() {
            return String::new();
        }
        let start = self.tokens[range.start].start as usize;
        let end = self.tokens[range.end - 1].end as usize;
        match storage.filter(|at| range.contains(at)) {
            Some(at) => {
                let keyword = self.tokens[at].range();
                format!(
                    "{}LLG_INTERNAL{}",
                    &self.text[start..keyword.start],
                    &self.text[keyword.end..end]
                )
            }
            None => self.text[start..end].to_owned(),
        }
    }

    fn declaration(&self, sym: Sym) -> String {
        let index = self.definition(sym);
        match &self.items[index].kind {
            ItemKind::Function { head, storage, .. } => {
                format!("{};", self.slice(head.clone(), *storage))
            }
            ItemKind::Object {
                declarators,
                storage,
                specifiers,
                ..
            } => {
                let declarator = declarators
                    .iter()
                    .find(|declarator| declarator.name == sym)
                    .map_or(0..0, |declarator| declarator.tokens.clone());
                format!(
                    "extern {}{} {};",
                    if storage.is_none() {
                        "LLG_INTERNAL "
                    } else {
                        ""
                    },
                    self.slice(specifiers.clone(), *storage),
                    self.slice(declarator, None)
                )
            }
            _ => String::new(),
        }
    }
}

struct Parser<'a, 't> {
    text: &'t str,
    tokens: &'a [Token],
    interner: &'a mut HashMap<&'t str, Sym>,
}

impl<'t> Parser<'_, 't> {
    fn spelling(&self, index: usize) -> &'t str {
        &self.text[self.tokens[index].range()]
    }

    fn intern(&mut self, name: &'t str) -> Sym {
        let next = self.interner.len() as Sym;
        *self.interner.entry(name).or_insert(next)
    }

    fn is_punct(&self, index: usize, spelling: &str) -> bool {
        self.tokens[index].kind == TokenKind::Punct && self.spelling(index) == spelling
    }

    /// `None` for text outside the emitter's grammar.
    fn items(&mut self) -> Option<Vec<Item>> {
        let mut items = Vec::new();
        let mut at = 0;
        let mut text_start = 0;
        let mut nesting = 0usize;
        let mut group = None;
        let mut groups = 0usize;
        while at < self.tokens.len() {
            let token = self.tokens[at];
            if token.kind == TokenKind::Directive {
                let directive = self.spelling(at);
                let body = directive.trim_start_matches('#').trim_start();
                let word = body
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .next()
                    .unwrap_or("");
                let mut item_group = group;
                match word {
                    "if" | "ifdef" | "ifndef" => {
                        if nesting == 0 {
                            group = Some(groups);
                            groups += 1;
                            item_group = group;
                        }
                        nesting += 1;
                    }
                    "endif" => {
                        nesting = nesting.checked_sub(1)?;
                        if nesting == 0 {
                            group = None;
                        }
                    }
                    _ => {}
                }
                let defines = match word {
                    "define" => {
                        let name = body["define".len()..]
                            .trim_start()
                            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                            .next()
                            .unwrap_or("");
                        (!name.is_empty()).then(|| self.intern(name))
                    }
                    _ => None,
                };
                items.push(Item {
                    text: text_start..token.end as usize,
                    tokens: at..at + 1,
                    kind: ItemKind::Directive { defines },
                    group: item_group,
                });
                text_start = token.end as usize;
                at += 1;
                continue;
            }
            let start = at;
            let mut depth = 0usize;
            let mut body = None;
            let mut assigned = false;
            let mut last_close_paren = false;
            loop {
                let token = *self.tokens.get(at)?;
                if token.kind == TokenKind::Directive {
                    if depth == 0 {
                        return None;
                    }
                    at += 1;
                    continue;
                }
                let spelling = self.spelling(at);
                let punct = token.kind == TokenKind::Punct;
                if punct {
                    match spelling {
                        "(" | "[" | "{" => {
                            if spelling == "{" && depth == 0 && !assigned && last_close_paren {
                                body = Some(at);
                            }
                            depth += 1;
                        }
                        ")" | "]" | "}" => {
                            depth = depth.checked_sub(1)?;
                            if depth == 0 && spelling == "}" && body.is_some() {
                                break;
                            }
                        }
                        "=" if depth == 0 => assigned = true,
                        ";" if depth == 0 => break,
                        _ => {}
                    }
                }
                if depth == 0 || (depth == 1 && punct && spelling == ")") {
                    last_close_paren = punct && spelling == ")";
                }
                at += 1;
            }
            let kind = match body {
                Some(open) => self.function(start..open)?,
                None => self.declaration(start..at)?,
            };
            items.push(Item {
                text: text_start..self.tokens[at].end as usize,
                tokens: start..at + 1,
                kind,
                group,
            });
            text_start = self.tokens[at].end as usize;
            at += 1;
        }
        (nesting == 0).then_some(items)
    }

    fn is_keyword(&self, index: usize) -> bool {
        let spelling = self.spelling(index);
        C_KEYWORDS.contains(&spelling) || ATTRIBUTE_MACROS.contains(&spelling)
    }

    fn skip_group(&self, open: usize, end: usize) -> usize {
        let mut depth = 0usize;
        for at in open..end {
            if self.tokens[at].kind == TokenKind::Punct {
                match self.spelling(at) {
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" | "}" => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            return at + 1;
                        }
                    }
                    _ => {}
                }
            }
        }
        end
    }

    fn declarator_name(&self, range: Range<usize>) -> Option<usize> {
        let mut at = range.start;
        let mut previous = None;
        while at < range.end {
            let token = self.tokens[at];
            let spelling = self.spelling(at);
            if token.kind == TokenKind::Ident && ATTRIBUTE_KEYWORDS.contains(&spelling) {
                at = if at + 1 < range.end && self.is_punct(at + 1, "(") {
                    self.skip_group(at + 1, range.end)
                } else {
                    at + 1
                };
                continue;
            }
            match token.kind {
                TokenKind::Punct => match spelling {
                    "{" => {
                        at = self.skip_group(at, range.end);
                        previous = None;
                        continue;
                    }
                    "(" => {
                        if previous.is_some() {
                            return previous;
                        }
                        // A parenthesized declarator, `(*name)(...)`.
                        let close = self.skip_group(at, range.end);
                        return (at + 1..close).find(|inner| {
                            self.tokens[*inner].kind == TokenKind::Ident && !self.is_keyword(*inner)
                        });
                    }
                    "[" => return previous,
                    "*" => previous = None,
                    _ => {}
                },
                TokenKind::Ident if !self.is_keyword(at) => previous = Some(at),
                _ => {}
            }
            at += 1;
        }
        previous
    }

    fn function(&mut self, head: Range<usize>) -> Option<ItemKind> {
        let name = self.declarator_name(head.clone())?;
        let keyword = |word: &str| {
            head.clone()
                .find(|at| self.tokens[*at].kind == TokenKind::Ident && self.spelling(*at) == word)
        };
        let storage = keyword("static");
        let inline = ["inline", "__inline", "__inline__"]
            .iter()
            .any(|word| keyword(word).is_some());
        Some(ItemKind::Function {
            name: self.intern(self.spelling(name)),
            storage,
            head,
            inline,
        })
    }

    fn declaration(&mut self, range: Range<usize>) -> Option<ItemKind> {
        if range.is_empty() {
            return None;
        }
        let first = self.spelling(range.start);
        if first == "typedef" || first == "_Static_assert" {
            return Some(ItemKind::Type);
        }
        // A tag definition without declarators: `struct x { ... };`.
        if matches!(first, "struct" | "union" | "enum") {
            if let Some(open) = range.clone().find(|at| self.is_punct(*at, "{")) {
                if self.skip_group(open, range.end) == range.end
                    && (range.start + 1..open).all(|at| self.tokens[at].kind == TokenKind::Ident)
                {
                    return Some(ItemKind::Type);
                }
            }
        }
        // `NAME(...);` at file scope is a macro: C11 declarations start with
        // a type.
        if self.tokens[range.start].kind == TokenKind::Ident
            && !self.is_keyword(range.start)
            && range.len() > 1
            && self.is_punct(range.start + 1, "(")
            && self.skip_group(range.start + 1, range.end) == range.end
        {
            return Some(ItemKind::Type);
        }
        let mut parts = Vec::new();
        let mut depth = 0usize;
        let mut part_start = range.start;
        let mut initializer = None;
        for at in range.clone() {
            if self.tokens[at].kind != TokenKind::Punct {
                continue;
            }
            match self.spelling(at) {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth = depth.checked_sub(1)?,
                "=" if depth == 0 && initializer.is_none() => initializer = Some(at),
                "," if depth == 0 => {
                    parts.push((part_start..initializer.unwrap_or(at), initializer.is_some()));
                    part_start = at + 1;
                    initializer = None;
                }
                _ => {}
            }
        }
        parts.push((
            part_start..initializer.unwrap_or(range.end),
            initializer.is_some(),
        ));
        let first_name = self.declarator_name(parts[0].0.clone())?;
        let in_specifiers = |parser: &Self, word: &str| {
            (range.start..first_name).any(|at| parser.spelling(at) == word)
        };
        let storage = (range.start..first_name)
            .find(|at| self.tokens[*at].kind == TokenKind::Ident && self.spelling(*at) == "static");
        if parts.len() == 1
            && !parts[0].1
            && first_name + 1 < parts[0].0.end
            && self.is_punct(first_name + 1, "(")
        {
            let name = self.intern(self.spelling(first_name));
            return Some(ItemKind::Prototype { name, storage });
        }
        if in_specifiers(self, "extern") {
            return parts
                .iter()
                .all(|(_, initialized)| !initialized)
                .then_some(ItemKind::Foreign);
        }
        let mut declarator_start = first_name;
        while declarator_start > parts[0].0.start
            && matches!(
                self.spelling(declarator_start - 1),
                "*" | "(" | "const" | "volatile" | "restrict"
            )
        {
            declarator_start -= 1;
        }
        while declarator_start < first_name
            && matches!(
                self.spelling(declarator_start),
                "const" | "volatile" | "restrict"
            )
        {
            declarator_start += 1;
        }
        let specifiers = range.start..declarator_start;
        let complete = !specifiers
            .clone()
            .any(|at| matches!(self.spelling(at), "{" | "struct" | "union" | "enum"));
        let base_type = specifiers
            .clone()
            .rev()
            .find(|at| {
                self.tokens[*at].kind == TokenKind::Ident
                    && !matches!(self.spelling(*at), "const" | "volatile" | "static")
                    && !ATTRIBUTE_MACROS.contains(&self.spelling(*at))
            })
            .map(|at| self.spelling(at));
        let mut exportable = complete;
        let mut value = storage.is_some()
            && complete
            && base_type.is_some_and(|base| VALUE_TYPES.contains(&base))
            && !range.clone().any(|at| self.is_punct(at, "&"));
        let constant_specifiers = specifiers.clone().any(|at| self.spelling(at) == "const");
        let mut declarators = Vec::with_capacity(parts.len());
        for (index, (tokens, initialized)) in parts.into_iter().enumerate() {
            let (tokens, name) = if index == 0 {
                (declarator_start..tokens.end, first_name)
            } else {
                let name = self.declarator_name(tokens.clone())?;
                (tokens, name)
            };
            // `name[]` is sized by its initializer: no complete type elsewhere.
            if tokens.clone().any(|at| {
                self.is_punct(at, "[") && at + 1 < tokens.end && self.is_punct(at + 1, "]")
            }) {
                exportable = false;
            }
            // The object itself is const: no pointer, or `const` after the
            // last `*`.
            let constant = match tokens.clone().rev().find(|at| self.is_punct(*at, "*")) {
                Some(star) => star + 1 < tokens.end && self.spelling(star + 1) == "const",
                None => constant_specifiers,
            };
            value &= constant && initialized;
            declarators.push(Declarator {
                name: self.intern(self.spelling(name)),
                tokens,
            });
        }
        Some(ItemKind::Object {
            declarators,
            storage,
            specifiers,
            exportable,
            value,
        })
    }
}

#[cfg(test)]
mod tests;
