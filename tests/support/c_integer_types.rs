//! Platform-width C integer types in C text: the scan that keeps runtime
//! sources (`runtime_strict_sources`) and generated models
//! (`generated_c_lint`) on fixed-width types.
#![allow(dead_code)]

/// C source text with comments, string literals and character literals
/// replaced by spaces; newlines are kept, so line numbers stay.
pub(crate) fn c_code_only(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let blank = |byte: u8| if byte == b'\n' { b'\n' } else { b' ' };
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'/' if bytes.get(at + 1) == Some(&b'/') => {
                while at < bytes.len() && bytes[at] != b'\n' {
                    out.push(b' ');
                    at += 1;
                }
            }
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                let end = text[at + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |offset| at + 2 + offset + 2);
                out.extend(bytes[at..end].iter().map(|&byte| blank(byte)));
                at = end;
            }
            quote @ (b'"' | b'\'') => {
                out.push(b' ');
                at += 1;
                while at < bytes.len() && bytes[at] != quote && bytes[at] != b'\n' {
                    let step = if bytes[at] == b'\\' { 2 } else { 1 };
                    let end = (at + step).min(bytes.len());
                    out.extend(bytes[at..end].iter().map(|&byte| blank(byte)));
                    at = end;
                }
                if at < bytes.len() && bytes[at] == quote {
                    out.push(b' ');
                    at += 1;
                }
            }
            byte => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The keywords of C11: never a routine name, so a file-scope
/// `void (*hook)(int)` is not taken for a standard routine's declaration.
pub(crate) const C_KEYWORDS: &[&str] = &[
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
    "_Alignas",
    "_Alignof",
    "_Atomic",
    "_Bool",
    "_Complex",
    "_Generic",
    "_Imaginary",
    "_Noreturn",
    "_Static_assert",
    "_Thread_local",
    "defined",
];

/// Identifier and punctuation tokens of code (comments and literals removed
/// by [`c_code_only`]), each with its zero-based line.
pub(crate) fn c_tokens(code: &str) -> Vec<(&str, usize)> {
    let mut tokens = Vec::new();
    for (line_index, line) in code.lines().enumerate() {
        let mut chars = line.char_indices().peekable();
        while let Some((start, c)) = chars.next() {
            if c.is_ascii_alphanumeric() || c == '_' {
                let mut end = start + c.len_utf8();
                while let Some(&(at, next)) = chars.peek() {
                    if !(next.is_ascii_alphanumeric() || next == '_') {
                        break;
                    }
                    end = at + next.len_utf8();
                    chars.next();
                }
                tokens.push((&line[start..end], line_index));
            } else if !c.is_whitespace() {
                tokens.push((&line[start..start + c.len_utf8()], line_index));
            }
        }
    }
    tokens
}

/// The routines `code` (a standard header, comments and literals removed)
/// declares: every identifier followed by `(` that is not a keyword.
pub(crate) fn declared_routines(code: &str, routines: &mut std::collections::BTreeSet<String>) {
    let tokens = c_tokens(code);
    for pair in tokens.windows(2) {
        let name = pair[0].0;
        if pair[1].0 == "("
            && name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && !C_KEYWORDS.contains(&name)
        {
            routines.insert(name.to_string());
        }
    }
}

/// Zero-based lines of `code` (comments and literals removed by
/// [`c_code_only`]) that name a platform-width integer type: `short`, `long`
/// or `long long`, signed or unsigned, and, when `scan_int` is set, `int`,
/// `unsigned` or `signed`. Two `long` forms stay allowed: `long double`, a
/// floating type (docs/cross_platform.md, arm64), and the casts
/// `(long long)` and `(unsigned long long)` that hand a 64-bit value to a
/// printf-family `%lld` or `%llu`. `int`, `unsigned` and `signed` are allowed
/// in a file-scope declaration of `main` or of a routine in `standard`, from
/// the start of the declaration through the `)` that closes its parameters:
/// the standard fixes those signatures.
pub(crate) fn platform_integer_type_lines(
    code: &str,
    scan_int: bool,
    standard: &std::collections::BTreeSet<String>,
) -> Vec<usize> {
    let tokens = c_tokens(code);
    let token = |index: usize| tokens.get(index).map_or("", |(text, _)| *text);
    // Preprocessor lines, with their backslash continuations.
    let mut directive = Vec::new();
    let mut continued = false;
    for line in code.lines() {
        let is_directive = continued || line.trim_start().starts_with('#');
        continued = is_directive && line.trim_end().ends_with('\\');
        directive.push(is_directive);
    }
    let mut standard_signature = vec![false; tokens.len()];
    let mut depth = 0i32;
    let mut start = 0usize;
    for (index, &(text, line)) in tokens.iter().enumerate() {
        if directive[line] {
            start = index + 1;
            continue;
        }
        match text {
            "{" => depth += 1,
            "}" => {
                depth -= 1;
                if depth == 0 {
                    start = index + 1;
                }
            }
            ";" if depth == 0 => start = index + 1,
            _ if depth == 0
                && token(index + 1) == "("
                && (text == "main" || standard.contains(text)) =>
            {
                let mut parens = 0i32;
                let mut close = index + 1;
                while close < tokens.len() {
                    match tokens[close].0 {
                        "(" => parens += 1,
                        ")" => {
                            parens -= 1;
                            if parens == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    close += 1;
                }
                let end = close.min(tokens.len() - 1);
                standard_signature[start..=end].fill(true);
            }
            _ => {}
        }
    }
    let mut lines = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        let (text, line) = tokens[index];
        let names = match text {
            "(" if token(index + 1) == "long"
                && token(index + 2) == "long"
                && token(index + 3) == ")" =>
            {
                index += 4;
                continue;
            }
            "(" if token(index + 1) == "unsigned"
                && token(index + 2) == "long"
                && token(index + 3) == "long"
                && token(index + 4) == ")" =>
            {
                index += 5;
                continue;
            }
            "long" if token(index + 1) == "double" => {
                index += 2;
                continue;
            }
            "short" | "long" => true,
            "int" | "unsigned" | "signed" => scan_int && !standard_signature[index],
            _ => false,
        };
        if names && lines.last() != Some(&line) {
            lines.push(line);
        }
        index += 1;
    }
    lines
}
