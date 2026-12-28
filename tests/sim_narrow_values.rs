//! Native lowering of narrow packed expressions (`emit_c/owned/narrow.rs`), tested at every width
//! from 1 to 64 through the whole pipeline. The expected text comes from plain Rust integer
//! arithmetic following IEEE 1800-2009 11.6 and 11.8, independent of the simulator's evaluator. A
//! second model compares each narrow result, with known or X/Z operands, against the same operation
//! on operands widened past 64 bits, which only the exact wide routines compute.
//! `tests/runtime_value_storage/narrow_differential_probe.c` checks the macros and the in-line
//! forms of the compact backend's exact branch against those routines.

use std::fmt::Write as _;

use crate::sim_cli;
use crate::sim_harness;

const SUITE: &str = "narrow_values";

/// Fixed-seed generator: the operands are the same on every run and host.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
}

fn mask(width: u32) -> u64 {
    u64::MAX >> (64 - width)
}

/// A packed operand: its bits, width and signedness.
#[derive(Clone, Copy)]
struct Operand {
    bits: u64,
    width: u32,
    signed: bool,
}

impl Operand {
    fn new(bits: u64, width: u32, signed: bool) -> Self {
        Self {
            bits: bits & mask(width),
            width,
            signed,
        }
    }
    /// The operand at `width` bits in an expression of signedness `signed`
    /// (11.8.2: sign extension only when the propagated type is signed).
    fn extended(self, width: u32, signed: bool) -> u64 {
        let negative = self.bits >> (self.width - 1) & 1 == 1;
        if signed && negative && width > self.width {
            (self.bits | !mask(self.width)) & mask(width)
        } else {
            self.bits & mask(width)
        }
    }
    fn as_i128(self) -> i128 {
        if self.signed && self.bits >> (self.width - 1) & 1 == 1 {
            i128::from(self.bits) - (1i128 << self.width)
        } else {
            i128::from(self.bits)
        }
    }
}

/// `%h` of a known value of `width` bits.
fn hex(bits: u128, width: u32) -> String {
    let digits = width.div_ceil(4) as usize;
    let bits = if width >= 128 {
        bits
    } else {
        bits & ((1u128 << width) - 1)
    };
    format!("{bits:0digits$x}")
}

/// The eight operand pairs of one width: edges first, then random words.
fn operand_pairs(width: u32, rng: &mut Rng) -> Vec<(u64, u64)> {
    let m = mask(width);
    let sign = 1u64 << (width - 1);
    vec![
        (0, m),
        (m, 1 & m),
        (sign, sign.wrapping_sub(1) & m),
        (m, m),
        (rng.next() & m, rng.next() & m),
        (rng.next() & m, sign | rng.next() & m),
        (sign | rng.next() & m, rng.next() & m),
        (rng.next() & m, rng.next() & m),
    ]
}

/// One `$display` of self-determined expressions over the operands of a
/// width, with the function computing each expected field.
type Field = (String, Box<dyn Fn(u64, u64, u64) -> String>);

fn binary_fields(w: u32, signed: bool) -> Vec<Field> {
    let (a, b) = if signed {
        (format!("sa{w}"), format!("sb{w}"))
    } else {
        (format!("ua{w}"), format!("ub{w}"))
    };
    let op = move |bits: u64| Operand::new(bits, w, signed);
    let wide = |value: i128| value as u128 as u64;
    let mut fields: Vec<Field> = Vec::new();
    let mut arithmetic = |symbol: &str, f: fn(u64, u64) -> u64| {
        fields.push((
            format!("{a} {symbol} {b}"),
            Box::new(move |x, y, _| hex(u128::from(f(x, y) & mask(w)), w)),
        ));
    };
    arithmetic("+", |x, y| x.wrapping_add(y));
    arithmetic("-", |x, y| x.wrapping_sub(y));
    arithmetic("*", |x, y| x.wrapping_mul(y));
    arithmetic("&", |x, y| x & y);
    arithmetic("|", |x, y| x | y);
    arithmetic("^", |x, y| x ^ y);
    arithmetic("~^", |x, y| !(x ^ y));
    let mut relation = |symbol: &str, f: fn(i128, i128) -> bool| {
        fields.push((
            format!("{a} {symbol} {b}"),
            Box::new(move |x, y, _| u8::from(f(op(x).as_i128(), op(y).as_i128())).to_string()),
        ));
    };
    relation("==", |x, y| x == y);
    relation("!=", |x, y| x != y);
    relation("===", |x, y| x == y);
    relation("!==", |x, y| x != y);
    relation("==?", |x, y| x == y);
    relation("<", |x, y| x < y);
    relation("<=", |x, y| x <= y);
    relation(">", |x, y| x > y);
    relation(">=", |x, y| x >= y);
    relation("&&", |x, y| x != 0 && y != 0);
    relation("||", |x, y| x != 0 || y != 0);
    relation("->", |x, y| x == 0 || y != 0);
    relation("<->", |x, y| (x != 0) == (y != 0));
    // Shifts by the run-time count `n` and by constants; the count is
    // unsigned and self-determined (11.4.10).
    let shift = move |x: u64, n: u64, right: bool, arithmetic: bool| {
        let value = op(x);
        let result = if !right {
            if n >= u64::from(w) {
                0
            } else {
                x << n
            }
        } else if arithmetic && signed {
            wide(value.as_i128() >> n.min(100))
        } else if n >= u64::from(w) {
            0
        } else {
            x >> n
        };
        hex(u128::from(result & mask(w)), w)
    };
    for (symbol, right, arithmetic) in [
        ("<<", false, false),
        (">>", true, false),
        ("<<<", false, true),
        (">>>", true, true),
    ] {
        fields.push((
            format!("{a} {symbol} n"),
            Box::new(move |x, _, n| shift(x, n, right, arithmetic)),
        ));
        let constant = u64::from(w / 2);
        fields.push((
            format!("{a} {symbol} {constant}"),
            Box::new(move |x, _, _| shift(x, constant, right, arithmetic)),
        ));
    }
    fields.push((
        format!("{a} >>> 7'd100"),
        Box::new(move |x, _, _| shift(x, 100, true, true)),
    ));
    fields
}

fn unary_fields(w: u32, signed: bool) -> Vec<Field> {
    let a = if signed {
        format!("sa{w}")
    } else {
        format!("ua{w}")
    };
    let b = if signed {
        format!("sb{w}")
    } else {
        format!("ub{w}")
    };
    let op = move |bits: u64| Operand::new(bits, w, signed);
    let bit = |value: bool| u8::from(value).to_string();
    let mut fields: Vec<Field> = vec![
        (
            format!("-{a}"),
            Box::new(move |x, _, _| hex(u128::from(x.wrapping_neg() & mask(w)), w)),
        ),
        (
            format!("~{a}"),
            Box::new(move |x, _, _| hex(u128::from(!x & mask(w)), w)),
        ),
        (format!("!{a}"), Box::new(move |x, _, _| bit(x == 0))),
        (format!("&{a}"), Box::new(move |x, _, _| bit(x == mask(w)))),
        (format!("~&{a}"), Box::new(move |x, _, _| bit(x != mask(w)))),
        (format!("|{a}"), Box::new(move |x, _, _| bit(x != 0))),
        (format!("~|{a}"), Box::new(move |x, _, _| bit(x == 0))),
        (
            format!("^{a}"),
            Box::new(move |x, _, _| bit(x.count_ones() % 2 == 1)),
        ),
        (
            format!("~^{a}"),
            Box::new(move |x, _, _| bit(x.count_ones() % 2 == 0)),
        ),
        // Concatenation and replication are unsigned and as wide as their
        // operands together (11.4.12), also beyond 64 bits.
        (
            format!("{{{a}, {b}}}"),
            Box::new(move |x, y, _| hex(u128::from(x) << w | u128::from(y), 2 * w)),
        ),
        (
            format!("{{2{{{a}}}}}"),
            Box::new(move |x, _, _| hex(u128::from(x) << w | u128::from(x), 2 * w)),
        ),
        // The conditional operator with a known selector (11.4.11).
        (
            format!("c ? {a} : {b}"),
            Box::new(move |x, y, n| hex(u128::from(if n & 1 == 1 { x } else { y }), w)),
        ),
        // Casts: truncation, and extension by the operand's sign (6.24.1).
        (
            format!("7'({a})"),
            Box::new(move |x, _, _| hex(u128::from(op(x).extended(7, signed)), 7)),
        ),
        (
            format!("64'({a})"),
            Box::new(move |x, _, _| hex(u128::from(op(x).extended(64, signed)), 64)),
        ),
        (
            format!("$signed({a}) < 0"),
            Box::new(move |x, _, _| bit(x >> (w - 1) & 1 == 1)),
        ),
        (
            format!("$unsigned({a}) > {b}"),
            Box::new(move |x, y, _| bit(x > y)),
        ),
        // A part select and a constant bit select are unsigned (11.8.1).
        (
            format!("{a}[{}:{}]", w - 1, w / 2),
            Box::new(move |x, _, _| hex(u128::from(x >> (w / 2)), w - w / 2)),
        ),
        (
            format!("{a}[{}]", w / 3),
            Box::new(move |x, _, _| bit(x >> (w / 3) & 1 == 1)),
        ),
        // A run-time bit select: X when the index is outside the vector
        // (11.5.1); `n` runs past the width.
        (
            format!("{a}[n]"),
            Box::new(move |x, _, n| {
                if n < u64::from(w) {
                    bit(x >> n & 1 == 1)
                } else {
                    "x".to_owned()
                }
            }),
        ),
    ];
    // An indexed part select inside the vector.
    let part = w.min(5);
    fields.push((
        format!("{a}[i +: {part}]"),
        Box::new(move |x, _, n| {
            let low = n % u64::from(w - part + 1);
            hex(u128::from(x >> low), part)
        }),
    ));
    fields.push((
        format!("{a}[j -: {part}]"),
        Box::new(move |x, _, n| {
            let low = n % u64::from(w - part + 1);
            hex(u128::from(x >> low), part)
        }),
    ));
    if !signed {
        // Division by a nonzero constant; the literal makes the expression
        // 32 bits wide at least and signed only if both operands are.
        let width = w.max(32);
        fields.push((
            format!("{a} / 32'd3"),
            Box::new(move |x, _, _| hex(u128::from(x / 3), width)),
        ));
        fields.push((
            format!("{a} % 32'd5"),
            Box::new(move |x, _, _| hex(u128::from(x % 5), width)),
        ));
    }
    fields
}

/// Operators on operands of different widths and signs: the result is as
/// wide as the wider operand and signed only if both are (11.6.1, 11.8.1).
fn mixed_fields(w: u32, v: u32) -> Vec<Field> {
    let mut fields: Vec<Field> = Vec::new();
    for (sa, sb) in [(false, false), (true, true), (true, false), (false, true)] {
        let a = format!("{}a{w}", if sa { 's' } else { 'u' });
        let b = format!("{}b{v}", if sb { 's' } else { 'u' });
        let (width, signed) = (w.max(v), sa && sb);
        let operands = move |x: u64, y: u64| {
            (
                Operand::new(x, w, sa).extended(width, signed),
                Operand::new(y, v, sb).extended(width, signed),
            )
        };
        fields.push((
            format!("{a} + {b}"),
            Box::new(move |x, y, _| {
                let (x, y) = operands(x, y);
                hex(u128::from(x.wrapping_add(y) & mask(width)), width)
            }),
        ));
        fields.push((
            format!("{a} ^ {b}"),
            Box::new(move |x, y, _| {
                let (x, y) = operands(x, y);
                hex(u128::from(x ^ y), width)
            }),
        ));
        fields.push((
            format!("{a} < {b}"),
            Box::new(move |x, y, _| {
                let (x, y) = operands(x, y);
                let (x, y) = (
                    Operand::new(x, width, signed).as_i128(),
                    Operand::new(y, width, signed).as_i128(),
                );
                u8::from(x < y).to_string()
            }),
        ));
        fields.push((
            format!("{a} == {b}"),
            Box::new(move |x, y, _| {
                let (x, y) = operands(x, y);
                u8::from(x == y).to_string()
            }),
        ));
    }
    fields
}

/// The model and its expected output for the operand widths `widths`.
fn known_operand_model(widths: &[u32]) -> (String, String) {
    let mut rng = Rng(0x243f_6a88_85a3_08d3 ^ u64::from(widths[0]));
    let mut source = String::from("module tb;\n  logic [6:0] n, i, j;\n  logic c;\n");
    let mut body = String::new();
    let mut expected = String::new();
    for &w in widths {
        // The second operand's other width for the mixed operators.
        let v = (w * 5 + 3) % 64 + 1;
        let _ = writeln!(
            source,
            "  logic [{0}:0] ua{w}, ub{w}; logic signed [{0}:0] sa{w}, sb{w};",
            w - 1
        );
        let pairs = operand_pairs(w, &mut rng);
        let other = operand_pairs(v, &mut rng);
        let _ = writeln!(
            source,
            "  logic [{0}:0] xb{w}; logic signed [{0}:0] yb{w};\n  logic [{1}:0] ta{w} [8]; logic [{1}:0] tb{w} [8]; logic [{0}:0] tx{w} [8];",
            v - 1,
            w - 1
        );
        let mut groups: Vec<Vec<Field>> = Vec::new();
        for signed in [false, true] {
            let mut fields = binary_fields(w, signed);
            fields.extend(unary_fields(w, signed));
            while !fields.is_empty() {
                let rest = fields.split_off(fields.len().min(8));
                groups.push(std::mem::replace(&mut fields, rest));
            }
        }
        // The mixed operators name their right operand `ub<v>`/`sb<v>`;
        // those are the aliases `xb<w>`/`yb<w>` of this width.
        let mut mixed = mixed_fields(w, v);
        for (text, _) in &mut mixed {
            *text = text
                .replace(&format!("ub{v}"), &format!("xb{w}"))
                .replace(&format!("sb{v}"), &format!("yb{w}"));
        }
        let mixed_start = groups.len();
        while !mixed.is_empty() {
            let rest = mixed.split_off(mixed.len().min(8));
            groups.push(std::mem::replace(&mut mixed, rest));
        }
        for (k, ((a, b), (_, x))) in pairs.iter().zip(&other).enumerate() {
            let _ = writeln!(
                body,
                "    ta{w}[{k}] = {w}'h{a:x}; tb{w}[{k}] = {w}'h{b:x}; tx{w}[{k}] = {v}'h{x:x};"
            );
        }
        let _ = writeln!(
            body,
            "    for (int k = 0; k < 8; k++) begin\n      ua{w} = ta{w}[k]; ub{w} = tb{w}[k]; sa{w} = ta{w}[k]; sb{w} = tb{w}[k]; xb{w} = tx{w}[k]; yb{w} = tx{w}[k];\n      n = 7'(k * 11 + {w} / 2); c = n[0]; i = n % {}; j = i + {};",
            w - w.min(5) + 1,
            w.min(5) - 1
        );
        for (index, group) in groups.iter().enumerate() {
            let format = vec!["%h"; group.len()].join(" ");
            let arguments = group
                .iter()
                .map(|(text, _)| text.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(
                body,
                "      $display(\"{w}.{index} {format}\", {arguments});"
            );
        }
        body.push_str("    end\n");
        for (k, ((a, b), (_, x))) in pairs.iter().zip(&other).enumerate() {
            let n = (k as u64 * 11 + u64::from(w) / 2) & 0x7f;
            for (index, group) in groups.iter().enumerate() {
                let second = if index >= mixed_start { *x } else { *b };
                let fields = group
                    .iter()
                    .map(|(_, expect)| expect(*a, second, n))
                    .collect::<Vec<_>>()
                    .join(" ");
                let _ = writeln!(expected, "{w}.{index} {fields}");
            }
        }
    }
    let _ = write!(
        source,
        "  initial begin\n{body}    $finish;\n  end\nendmodule\n"
    );
    (source, expected)
}

fn known_operands_match_independent_arithmetic(shard: u32) {
    let widths = (1..=64).filter(|w| w % 4 == shard).collect::<Vec<u32>>();
    let (source, expected) = known_operand_model(&widths);
    let run = sim_harness::run_generated_sim(&source, "tb", &format!("narrow-known-{shard}"))
        .unwrap_or_else(|error| panic!("{error}"));
    // The operators are in the model as native expressions.
    for native in [
        "LLG_NV_ADD(",
        "LLG_NV_MUL(",
        "LLG_NV_XNOR(",
        "LLG_NV_SLT(",
        "LLG_NV_SHLV(",
        "LLG_NV_ASHRV(",
        "LLG_NV_MUX(",
        "LLG_NV_CONCAT(",
        "LLG_NV_PART(",
        "LLG_NV_SXT(",
        "LLG_NV_RXOR(",
        "LLG_NV_DIV(",
        "LLG_NV_BELOW(",
    ] {
        assert!(run.model_c.contains(native), "model has no {native}");
    }
    let mismatch = run
        .stdout
        .lines()
        .zip(expected.lines())
        .enumerate()
        .find(|(_, (actual, wanted))| actual != wanted);
    if let Some((line, (actual, wanted))) = mismatch {
        panic!("output line {line}: got `{actual}`, expected `{wanted}`");
    }
    assert_eq!(run.stdout.lines().count(), expected.lines().count());
}

#[test]
fn known_operands_match_independent_arithmetic_widths_4n() {
    known_operands_match_independent_arithmetic(0);
}

#[test]
fn known_operands_match_independent_arithmetic_widths_4n_plus_1() {
    known_operands_match_independent_arithmetic(1);
}

#[test]
fn known_operands_match_independent_arithmetic_widths_4n_plus_2() {
    known_operands_match_independent_arithmetic(2);
}

#[test]
fn known_operands_match_independent_arithmetic_widths_4n_plus_3() {
    known_operands_match_independent_arithmetic(3);
}

/// A model that computes each operator on `w`-bit operands, which the native
/// path evaluates when they are known, and on the same operands widened by 70
/// bits, which only the exact wide routines evaluate, and counts results that
/// are not identical (`!==`). The operands include X and Z bits, so the
/// narrow exact branch is compared with the wide routines as well.
fn narrow_against_wide_model(widths: &[u32]) -> (String, usize) {
    let mut rng = Rng(0x1319_8a2e_0370_7344 ^ u64::from(widths[0]));
    let mut source = String::from(
        "module tb;\n  int checks = 0, mismatches = 0;\n  logic [6:0] n;\n  logic c;\n",
    );
    let mut body = String::new();
    let mut checks = 0;
    for &w in widths {
        let wide = w + 70;
        let _ = writeln!(
            source,
            "  logic [{0}:0] ua{w}, ub{w}, ta{w} [12], tb{w} [12]; logic signed [{0}:0] sa{w}, sb{w};\n  logic [{1}:0] wa{w}, wb{w}; logic signed [{1}:0] xa{w}, xb{w};",
            w - 1,
            wide - 1
        );
        let m = mask(w);
        for k in 0..12 {
            // Four known pairs, then pairs with X and Z bits in either or
            // both operands.
            let literal = |rng: &mut Rng, unknown: u32| {
                let bits = rng.next() & m;
                let (x, z) = match unknown {
                    0 => (0, 0),
                    1 => (1u64 << (rng.next() % u64::from(w)), 0),
                    2 => (0, 1u64 << (rng.next() % u64::from(w))),
                    3 => (rng.next() & m, 0),
                    _ => (m, 0),
                };
                (0..w)
                    .rev()
                    .map(|bit| {
                        if x >> bit & 1 == 1 {
                            'x'
                        } else if z >> bit & 1 == 1 {
                            'z'
                        } else if bits >> bit & 1 == 1 {
                            '1'
                        } else {
                            '0'
                        }
                    })
                    .collect::<String>()
            };
            let (ka, kb) = match k {
                0..=3 => (0, 0),
                4 => (1, 0),
                5 => (0, 2),
                6 => (3, 0),
                7 => (0, 3),
                8 => (4, 0),
                9 => (1, 2),
                10 => (2, 1),
                _ => (3, 4),
            };
            let (a, b) = (literal(&mut rng, ka), literal(&mut rng, kb));
            let _ = writeln!(body, "    ta{w}[{k}] = {w}'b{a}; tb{w}[{k}] = {w}'b{b};");
        }
        let _ = writeln!(
            body,
            "    for (int k = 0; k < 12; k++) begin\n      ua{w} = ta{w}[k]; ub{w} = tb{w}[k]; sa{w} = ta{w}[k]; sb{w} = tb{w}[k];\n      wa{w} = ua{w}; wb{w} = ub{w}; xa{w} = sa{w}; xb{w} = sb{w};\n      n = 7'(k * 7 + {w} / 3); c = ub{w}[0];"
        );
        // (narrow expression, wide expression, bits compared)
        let mut pairs: Vec<(String, String, u32)> = Vec::new();
        for op in ["+", "-", "*", "&", "|", "^", "~^"] {
            pairs.push((format!("ua{w} {op} ub{w}"), format!("wa{w} {op} wb{w}"), w));
            pairs.push((format!("sa{w} {op} sb{w}"), format!("xa{w} {op} xb{w}"), w));
        }
        for op in [
            "==", "!=", "===", "!==", "<", "<=", ">", ">=", "&&", "||", "->", "<->",
        ] {
            pairs.push((format!("ua{w} {op} ub{w}"), format!("wa{w} {op} wb{w}"), 1));
            pairs.push((format!("sa{w} {op} sb{w}"), format!("xa{w} {op} xb{w}"), 1));
        }
        for op in ["!", "&", "|", "^", "~&", "~|", "~^"] {
            // A reduction of the widened operand also sees its zero
            // extension: only the operators where that changes nothing.
            if matches!(op, "!" | "|" | "~|" | "^" | "~^") {
                pairs.push((format!("{op}ua{w}"), format!("{op}wa{w}"), 1));
            }
        }
        pairs.push((format!("-ua{w}"), format!("-wa{w}"), w));
        pairs.push((format!("~ua{w}"), format!("~wa{w}"), w));
        pairs.push((format!("ua{w} << n"), format!("wa{w} << n"), w));
        pairs.push((format!("ua{w} >> n"), format!("(wa{w} >> n)"), w));
        pairs.push((format!("sa{w} >>> n"), format!("(xa{w} >>> n)"), w));
        // A count that may be X or Z.
        pairs.push((
            format!("ua{w} << ub{w}[0]"),
            format!("wa{w} << wb{w}[0]"),
            w,
        ));
        pairs.push((
            format!("c ? ua{w} : ub{w}"),
            format!("c ? wa{w} : wb{w}"),
            w,
        ));
        pairs.push((format!("ua{w}[n]"), format!("wa{w}[n]"), 1));
        let part = w.min(6);
        pairs.push((
            format!("ua{w}[n[2:0] +: {part}]"),
            format!("wa{w}[n[2:0] +: {part}]"),
            part,
        ));
        for (narrow, wide_expr, bits) in &pairs {
            // A bit or part select of the widened operand at an index past
            // the narrow width reads its zero extension, not X: compare
            // only inside the narrow vector.
            let guard = if narrow.contains("[n") {
                format!(
                    "if (n + {} <= {w}) ",
                    if narrow.contains("+:") { part } else { 1 }
                )
            } else {
                String::new()
            };
            let _ = writeln!(
                body,
                "      {guard}begin checks++; if (({bits})'({narrow}) !== ({bits})'({wide_expr})) begin mismatches++; $display(\"mismatch w={w} k=%0d: {narrow}\", k); end end"
            );
        }
        body.push_str("    end\n");
        checks += pairs.len();
    }
    let _ = write!(
        source,
        "  initial begin\n{body}    $display(\"mismatches=%0d\", mismatches);\n    $finish;\n  end\nendmodule\n"
    );
    (source, checks)
}

/// Widths at and next to the byte, word and limb boundaries; the tests above
/// run every width against independent arithmetic.
const BOUNDARY_WIDTHS: [u32; 16] = [1, 2, 3, 7, 8, 9, 15, 16, 17, 31, 32, 33, 47, 48, 63, 64];

fn narrow_agrees_with_wide_exact_evaluation(widths: &[u32], tag: &str) {
    let (source, checks) = narrow_against_wide_model(widths);
    assert!(checks > 0);
    let run = sim_harness::run_generated_sim(&source, "tb", tag)
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(run.model_c.contains("llg_nv_put("));
    assert_eq!(run.stdout, "mismatches=0\n", "{}", run.stdout);
}

#[test]
fn narrow_agrees_with_wide_exact_evaluation_low_widths() {
    narrow_agrees_with_wide_exact_evaluation(&BOUNDARY_WIDTHS[..8], "narrow-wide-low");
}

#[test]
fn narrow_agrees_with_wide_exact_evaluation_high_widths() {
    narrow_agrees_with_wide_exact_evaluation(&BOUNDARY_WIDTHS[8..], "narrow-wide-high");
}

/// A native tree is one C expression. C11 5.2.4.1 guarantees 63 nesting levels
/// of parenthesized expressions within a full expression, so an expression
/// deeper than that is cut into several trees: Clang, where it is installed,
/// parses the model of a long operator chain and a long concatenation with
/// that limit.
#[test]
fn deep_expressions_stay_within_the_c_nesting_limit() {
    let mut source = String::from("module tb;\n  logic [7:0] v [80];\n  logic [7:0] sum;\n  logic b [64];\n  logic [63:0] cat;\n  logic signed [15:0] s;\n  initial begin\n    for (int i = 0; i < 80; i++) v[i] = 8'(i * 3);\n    for (int i = 0; i < 64; i++) b[i] = i[0] ^ i[2];\n    s = -16'sd3;\n    sum = ");
    let chain = (0..80)
        .map(|i| format!("(v[{i}] ^ 8'(s >>> {}))", i % 7))
        .collect::<Vec<_>>()
        .join(" + ");
    let concat = (0..64)
        .map(|i| format!("b[{i}]"))
        .collect::<Vec<_>>()
        .join(", ");
    let _ = write!(
        source,
        "{chain};\n    cat = {{{concat}}};\n    $display(\"%0d %h\", sum, cat);\n    $finish;\n  end\nendmodule\n"
    );
    let run = sim_harness::run_generated_sim(&source, "tb", "narrow-nesting")
        .unwrap_or_else(|error| panic!("{error}"));
    let sum = (0..80u64).fold(0u64, |sum, i| {
        let shifted = ((-3i64) >> (i % 7)) as u64 & 0xff;
        sum + (((i * 3) & 0xff) ^ shifted)
    }) & 0xff;
    let cat = (0..64u64).fold(0u64, |cat, i| cat << 1 | ((i ^ i >> 2) & 1));
    assert_eq!(run.stdout, format!("{sum} {cat:016x}\n"));
    assert!(run.model_c.contains("LLG_NV_CONCAT("));
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let config = llg::sim::value_backend::ValueConfig::default();
    let mut command = std::process::Command::new("clang");
    command
        .args([
            "-x",
            "c",
            "-std=c11",
            "-fsyntax-only",
            "-fbracket-depth=63",
            "-w",
        ])
        .arg(format!("-DLLG_SV4_USE_GMP={}", config.backend.selector()))
        .arg(format!(
            "-DLLG_SV4_GMP_KERNELS={}",
            config.kernel.selector()
        ))
        .arg(format!("-I{}", root.join("src/sim/rt").display()))
        .arg("-")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let Ok(mut child) = command.spawn() else {
        eprintln!("SKIP: clang is not installed; the nesting limit was not checked");
        return;
    };
    use std::io::Write as _;
    child
        .stdin
        .take()
        .expect("clang stdin")
        .write_all(run.model_c.as_bytes())
        .expect("write the model to clang");
    let output = child.wait_with_output().expect("wait for clang");
    assert!(
        output.status.success(),
        "clang -fbracket-depth=63 rejected the model:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Language-level cases with expected output from the LRM tables: X and Z
/// operands of every lowered operator, signed and unsigned mixes, shifts by
/// unknown and oversized counts, selects out of range, conversions.
#[test]
fn unknown_operands_follow_the_four_state_tables() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "unknown_operands",
        include_str!("fixtures/sim/narrow_values/unknown_operands.out"),
        &[],
        &[],
    );
}

/// The exact branch computes trees from both planes of their leaves on the
/// compact backend (`emit_c/owned/narrow/xforms.rs`) and calls the four-state
/// routines on the legacy one: every operator with an in-line form, at 1, 32,
/// 33, 63 and 64 bits, unsigned and signed, in a printed temporary, a
/// condition, blocking (also two-state), combinational and nonblocking stores
/// and a function's local, with and without the VPI catalog.
#[test]
fn unknown_operands_take_the_inline_forms() {
    let expected = include_str!("fixtures/sim/narrow_values/unknown_forms.out");
    for extra in [&[][..], &["--vpi"]] {
        sim_cli::run_case_backend_parity(SUITE, "unknown_forms", expected, extra, &[]);
    }
    let source = include_str!("fixtures/sim/narrow_values/unknown_forms.sv");
    let run = sim_harness::run_generated_sim(source, "tb", "unknown-forms")
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(run.stdout, expected);
    let model = &run.model_c;
    for form in [
        "LLG_NX_MUX_A(",
        "LLG_NX_BIT(",
        "LLG_NX_WINDOW(",
        "LLG_NX_TRUE(",
    ] {
        assert!(model.contains(form), "{form} missing");
    }
    // A bit select and a shift at a run-time index or count call no routine.
    assert!(!model.contains("sv4_bit_select_value"), "{model}");
    assert!(!model.contains("sv4_shl_to("), "{model}");
}

/// Case, casez and casex statements, plain and qualified by unique, unique0
/// and priority, whose selector holds X or Z: a constant item of the
/// selector's width is compared with both planes of the selector in line on
/// the compact backend, and an exact case of known items compares none when
/// the selector holds an X or Z bit (`emit_c/owned/statements.rs`).
#[test]
fn case_items_compare_by_words() {
    let expected = include_str!("fixtures/sim/narrow_values/case_items.out");
    sim_cli::run_case_backend_parity(SUITE, "case_items", expected, &[], &[]);
    let source = include_str!("fixtures/sim/narrow_values/case_items.sv");
    let run = sim_harness::run_generated_sim(source, "tb", "case-items")
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(run.stdout, expected);
    let model = &run.model_c;
    for form in ["LLG_NX_SAME(", "LLG_NX_CASEZ(", "LLG_NX_CASEX("] {
        assert!(model.contains(form), "{form} missing");
    }
    for routine in ["sv4_case_eq", "sv4_casez_eq", "sv4_casex_eq"] {
        assert!(!model.contains(routine), "{routine} called");
    }
    // `known_case`: no compare follows the switch on a known selector.
    assert!(
        model.contains("    case 127ULL: _llg_pi32_0 = 2; break;\n    default: break;\n    }\n    }\n    switch (_llg_pi32_0) {"),
        "{model}"
    );
}

/// Ports bound to parts of resolved nets read in short-circuit operators,
/// conditionals, joins and selects, with Z and X in the nets: a tree reads
/// the alias's visible value in place (`Frame::operand`) and computes the
/// exact branch with the in-line forms.
#[test]
fn net_alias_reads_are_tree_leaves() {
    let expected = include_str!("fixtures/sim/narrow_values/alias_leaves.out");
    for extra in [&[][..], &["--vpi"]] {
        sim_cli::run_case_backend_parity(SUITE, "alias_leaves", expected, extra, &[]);
    }
    let source = include_str!("fixtures/sim/narrow_values/alias_leaves.sv");
    let run = sim_harness::run_generated_sim(source, "tb", "alias-leaves")
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(run.stdout, expected);
    let model = &run.model_c;
    assert!(model.contains("LLG_NV_B(&llg_net_alias_"), "{model}");
    assert!(
        model
            .lines()
            .any(|line| line.contains("LLG_NX_MUX_A(") && line.contains(".visible, 4, 0)")),
        "{model}"
    );
    assert!(!model.contains("LLG_NV_TB("), "{model}");
}

/// Conversions to two-state types of four-state values with X and Z: a
/// value converted once is not converted again, and a narrow one is
/// converted in line (`LLG_NX_K`) on the compact backend.
#[test]
fn two_state_conversions_take_the_inline_form() {
    let expected = include_str!("fixtures/sim/narrow_values/two_state_values.out");
    sim_cli::run_case_backend_parity(SUITE, "two_state_values", expected, &[], &[]);
    let source = include_str!("fixtures/sim/narrow_values/two_state_values.sv");
    let run = sim_harness::run_generated_sim(source, "tb", "two-state-values")
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(run.stdout, expected);
    let model = &run.model_c;
    let lines: Vec<&str> = model.lines().collect();
    assert!(
        !lines
            .windows(2)
            .any(|pair| pair[0] == pair[1] && pair[0].contains("sv4_to_two_state")),
        "{model}"
    );
    // `twice(a)`: the argument's tree converts it, nothing after.
    assert!(
        model.contains(
            "llg_nv_put(&_llg_t[0], LLG_NV_A(&G_tb_a, 32, 0), 32, 1);\n    }\n    fn_tb_twice("
        ),
        "{model}"
    );
}

/// `&&`, `||` and `->` whose right operand has effects (calls, a system
/// function, queue methods) with 0, 1, X and Z left operands: the left
/// operand alone decides or the right one runs, and on the compact backend
/// both operands are combined in line (`Frame::logical_form`), with calls,
/// system functions and queue methods that run first as tree leaves.
#[test]
fn short_circuits_with_effects_combine_in_line() {
    let expected = include_str!("fixtures/sim/narrow_values/short_circuits.out");
    for extra in [&[][..], &["--vpi"]] {
        sim_cli::run_case_backend_parity(SUITE, "short_circuits", expected, extra, &[]);
    }
    let source = include_str!("fixtures/sim/narrow_values/short_circuits.sv");
    let run = sim_harness::run_generated_sim(source, "tb", "short-circuits")
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(run.stdout, expected);
    let model = &run.model_c;
    for form in ["LLG_NX_LAND_A(", "LLG_NX_LOR_A(", "LLG_NX_LIMPL_A("] {
        assert!(model.contains(form), "{form} missing");
    }
    for routine in [
        "sv4_logand_to(",
        "sv4_logor_to(",
        "sv4_logimpl_to(",
        "sv4_to_bool_at(",
        "sv4_gt_to(",
    ] {
        assert!(!model.contains(routine), "{routine} called");
    }
}

/// Conditions on cells of arrays read in generate bodies, on short-circuit
/// results, on conditional operators with an X condition, on ports bound to
/// parts of resolved nets passed to functions and on sampled values of an
/// assertion: each tests its temporary's words in place, and the copies of
/// alias cells and sampled images put their words.
#[test]
fn conditions_test_temporaries_by_their_words() {
    let expected = include_str!("fixtures/sim/narrow_values/condition_temporaries.out");
    for extra in [&[][..], &["--vpi"]] {
        sim_cli::run_case_backend_parity(SUITE, "condition_temporaries", expected, extra, &[]);
    }
    let source = include_str!("fixtures/sim/narrow_values/condition_temporaries.sv");
    let run = sim_harness::run_generated_sim(source, "tb", "condition-temporaries")
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(run.stdout, expected);
    let model = &run.model_c;
    for routine in [
        "sv4_to_bool_at(",
        "sv4_is_unknown_at(",
        "llg_net_alias_read",
        "sv4_logand_to(",
        "sv4_logor_to(",
    ] {
        assert!(!model.contains(routine), "{routine} called");
    }
    assert!(model.contains("LLG_NV_A(llg_sampled_"), "{model}");
    assert!(model.contains(".visible, 4, 0), LLG_NV_B("), "{model}");
}

#[test]
fn shapes_selects_and_conversions() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "shapes_and_selects",
        include_str!("fixtures/sim/narrow_values/shapes_and_selects.out"),
        &[],
        &[],
    );
}

/// Signed elements stay signed after a write through a composite reference
/// (an array passed by `ref` and reversed in the callee): the reference's
/// parts carry their storage's sign.
#[test]
fn signed_elements_stay_signed_after_reference_writes() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "signed_storage_writers",
        include_str!("fixtures/sim/narrow_values/signed_storage_writers.out"),
        &[],
        &[],
    );
}

/// A signed target of an assignment pattern on the left-hand side stays
/// signed: the slice it receives takes the sign the lowering typed it with.
#[test]
fn signed_pattern_targets_stay_signed() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "signed_pattern_targets",
        include_str!("fixtures/sim/narrow_values/signed_pattern_targets.out"),
        &[],
        &[],
    );
}

/// A pattern identifier bound to a signed member is signed: the member it
/// receives takes the sign the pattern check records.
#[test]
fn signed_pattern_bindings_stay_signed() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "signed_pattern_bindings",
        include_str!("fixtures/sim/narrow_values/signed_pattern_bindings.out"),
        &[],
        &[],
    );
}

/// Locals initialized from literals, two-state locals fed X and Z, and whole
/// element reads at in-range, out-of-range, unknown and run-time indices,
/// alone and in `--vpi` and wave builds, which keep frame cells' owners.
#[test]
fn narrow_owners_keep_values_and_defaults() {
    let expected = include_str!("fixtures/sim/narrow_values/narrow_owners.out");
    for extra in [&[][..], &["--vpi"], &["--wave", "owners.vcd"]] {
        sim_cli::run_case_backend_parity(SUITE, "narrow_owners", expected, extra, &[]);
    }
}

/// Whole element reads in shared generate lanes put the cell's words, or the
/// element's default, into a temporary; signals, elements and locals tested
/// as conditions give their truth from their words. Plain, `--vpi` and wave
/// builds print the same.
#[test]
fn cell_reads_and_leaf_conditions_take_words_in_place() {
    let expected = include_str!("fixtures/sim/narrow_values/cell_reads.out");
    for extra in [&[][..], &["--vpi"], &["--wave", "reads.vcd"]] {
        sim_cli::run_case_backend_parity(SUITE, "cell_reads", expected, extra, &[]);
    }
    let source = include_str!("fixtures/sim/narrow_values/cell_reads.sv");
    let run = sim_harness::run_generated_sim(source, "tb", "cell-reads")
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(run.stdout, expected);
    let model = &run.model_c;
    assert!(!model.contains("? sv4_clone("), "{model}");
    assert!(model.contains("else llg_nv_put_x(&_llg_t["), "{model}");
    assert!(model.contains("else llg_nv_put(&_llg_t["), "{model}");
    assert!(model.contains(" & ~LLG_NV_B("), "{model}");
}

/// Blocking stores of 1 to 64 bits into bits, parts and indexed parts of
/// variables, locals, array cells and a combinational member's output of 1 to
/// 300 bits, at offsets inside and outside the target and at X and Z
/// offsets, take the words of the value (`llg_ba_bits_v` and its local and
/// member forms) and write only the bits inside (IEEE 1800-2009 11.5.1); a
/// `--vpi` build publishes the locals instead.
#[test]
fn part_stores_write_the_bits_inside_the_target() {
    let expected = include_str!("fixtures/sim/narrow_values/part_stores.out");
    for extra in [&[][..], &["--vpi"]] {
        sim_cli::run_case_backend_parity(SUITE, "part_stores", expected, extra, &[]);
    }
    let source = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/sim/narrow_values/part_stores.sv"),
    )
    .expect("part stores fixture");
    let run = sim_harness::run_generated_sim(&source, "tb", "part-stores")
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(run.stdout, expected);
    for entry in [
        "llg_ba_bits_v(",
        "llg_ba_local_bits_v(",
        "llg_comb_store_bits_v(",
    ] {
        assert!(run.model_c.contains(entry), "no {entry}");
    }
    for plan in [
        "sv4_select_plan_",
        "llg_ba_selected(",
        "llg_ba_local_selected(",
    ] {
        assert!(!run.model_c.contains(plan), "{plan} remains");
    }
}

/// A write of the value a narrow variable holds, X or Z included, wakes no
/// waiter; any other write does.
#[test]
fn narrow_writes_wake_on_changes_only() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "narrow_wakeups",
        include_str!("fixtures/sim/narrow_values/narrow_wakeups.out"),
        &[],
        &[],
    );
}

/// A store into a temporary is inline (`llg_nv_put`). After a move out of
/// the first temporary into a model global, GCC's optimizer threads the
/// infeasible path on which the temporary array is that global and reported
/// the store into the second temporary as a write past the global
/// (`-Wstringop-overflow`). The model of two initialized variables, built
/// with the flags of a model build, must compile without a warning.
#[test]
fn inline_stores_compile_without_optimizer_warnings() {
    let source = "module tb;\n  logic rst = 1'b1;\n  logic stall = 1'b0;\n  logic [7:0] din = '0;\n  logic [7:0] dout;\n  initial begin\n    #1 $display(\"%b %b %h %h\", rst, stall, din, dout);\n    $finish;\n  end\nendmodule\n";
    let run = sim_harness::run_generated_sim(source, "tb", "narrow-warnings")
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(run.stdout, "1 0 00 xx\n");
    assert!(run.model_c.contains("llg_nv_put("));
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let config = llg::sim::value_backend::ValueConfig::default();
    let objects = sim_harness::TempDir::new("narrow-warnings-gcc").expect("gcc output directory");
    let mut command = std::process::Command::new("gcc");
    command
        .args([
            "-x",
            "c",
            "-std=c11",
            "-O3",
            "-Wall",
            "-Wno-unused-function",
        ])
        .args([
            "-Wno-misleading-indentation",
            "-ffp-contract=off",
            "-DNDEBUG",
            "-c",
        ])
        .arg(format!("-DLLG_SV4_USE_GMP={}", config.backend.selector()))
        .arg(format!(
            "-DLLG_SV4_GMP_KERNELS={}",
            config.kernel.selector()
        ))
        .arg(format!("-I{}", root.join("src/sim/rt").display()))
        .arg("-o")
        .arg(objects.path().join("model.o"))
        .arg("-")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let Ok(mut child) = command.spawn() else {
        eprintln!("SKIP: gcc is not installed; the optimized build was not checked");
        return;
    };
    use std::io::Write as _;
    child
        .stdin
        .take()
        .expect("gcc stdin")
        .write_all(run.model_c.as_bytes())
        .expect("write the model to gcc");
    let output = child.wait_with_output().expect("wait for gcc");
    let diagnostics = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && !diagnostics.contains("warning"),
        "gcc -O3 -Wall reported:\n{diagnostics}"
    );
}
