//! Value classes: the representation a packed value takes from two static
//! facts of its type, the width and whether it is four-state. This is the
//! single source of that mapping; `rt/value/class.h` holds the C types and
//! kernels, which every model pins against this table ([`layout_asserts`]).
//! Layouts and the phases that adopt them: `rt/values.md`, "Value classes".

/// Widest value of a wide class; a wider value keeps the descriptor. It
/// bounds the code of fixed-trip word loops and the size of a value kept in
/// frames, not any design (`LLG_CLASS_WIDE_MAX_BITS` in `class.h`).
pub(crate) const CLASS_WIDE_MAX_BITS: u32 = 4096;

/// Widest narrow value: one word per plane.
pub(crate) const CLASS_NARROW_MAX_BITS: u32 = u64::BITS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ValueClass {
    /// Two-state, 1 bit: `uint8_t` 0 or 1.
    B1,
    /// Four-state, 1 bit: both planes in one byte, `A | B << 1`.
    L1,
    /// Two-state, 2 to 64 bits, in the next of 8, 16, 32 or 64 bits.
    B(u32),
    /// Four-state, 2 to 64 bits: both planes, each in the next of 8, 16, 32
    /// or 64 bits.
    L(u32),
    /// Two-state, 65 to [`CLASS_WIDE_MAX_BITS`] bits: the A plane in this
    /// many words.
    Bw(u32),
    /// Four-state, 65 to [`CLASS_WIDE_MAX_BITS`] bits: the A plane in this
    /// many words and B out of line, allocated only while the value has an
    /// X or Z bit.
    Lw(u32),
    /// Everything else (no static width, or wider than the bound): the
    /// descriptor.
    G,
}

impl ValueClass {
    /// The class of a value of `width` bits (0 for a type without a static
    /// packed width), four-state or two-state.
    pub(crate) fn of(width: u32, four_state: bool) -> Self {
        match width {
            0 => Self::G,
            1 if four_state => Self::L1,
            1 => Self::B1,
            2..=CLASS_NARROW_MAX_BITS => {
                let container = width.next_power_of_two().max(8);
                if four_state {
                    Self::L(container)
                } else {
                    Self::B(container)
                }
            }
            _ if width <= CLASS_WIDE_MAX_BITS => {
                let words = width.div_ceil(u64::BITS);
                if four_state {
                    Self::Lw(words)
                } else {
                    Self::Bw(words)
                }
            }
            _ => Self::G,
        }
    }

    /// Whether a value of this class is one word per plane, handed to its
    /// consumer by value.
    pub(crate) fn narrow(self) -> bool {
        matches!(self, Self::B1 | Self::L1 | Self::B(_) | Self::L(_))
    }

    /// The C type of a value of this class (`class.h`).
    pub(crate) fn c_type(self) -> String {
        match self {
            Self::B1 => "llg_b1_t".to_owned(),
            Self::L1 => "llg_l1_t".to_owned(),
            Self::B(bits) => format!("llg_b{bits}_t"),
            Self::L(bits) => format!("llg_l{bits}_t"),
            Self::Bw(words) => format!("LLG_CLASS_BW_T({words})"),
            Self::Lw(words) => format!("LLG_CLASS_LW_T({words})"),
            Self::G => "sv4_t".to_owned(),
        }
    }

    /// `sizeof` of the C type on a 64-bit host; 0 for the descriptor, whose
    /// size `ValueBackend::descriptor_bytes` owns.
    pub(crate) fn bytes(self) -> usize {
        match self {
            Self::B1 | Self::L1 => 1,
            Self::B(bits) => bits as usize / 8,
            Self::L(bits) => 2 * (bits as usize / 8),
            Self::Bw(words) => 8 * words as usize,
            Self::Lw(words) => 8 * words as usize + 8,
            Self::G => 0,
        }
    }
}

/// The narrow classes, each once: what [`layout_asserts`] pins.
fn narrow_classes() -> impl Iterator<Item = ValueClass> {
    [1, 8, 16, 32, 64]
        .into_iter()
        .flat_map(|width| [ValueClass::of(width, false), ValueClass::of(width, true)])
}

/// The model prelude's checks that `class.h` has the layouts of this table.
pub(crate) fn layout_asserts() -> String {
    let mut text = format!(
        "_Static_assert(LLG_CLASS_WIDE_MAX_BITS == {CLASS_WIDE_MAX_BITS}u, \"value class bound mismatch\");\n\
         _Static_assert(LLG_CLASS_TREE_WORDS == {}u, \"wide tree scratch mismatch\");\n",
        super::wide::WIDE_TREE_MAX_WORDS
    );
    for class in narrow_classes() {
        text.push_str(&format!(
            "_Static_assert(sizeof({}) == {}, \"value class layout mismatch\");\n",
            class.c_type(),
            class.bytes()
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_narrow_width_has_its_container() {
        for width in 1..=CLASS_NARROW_MAX_BITS {
            for four_state in [false, true] {
                let class = ValueClass::of(width, four_state);
                assert!(class.narrow(), "{width} bits");
                let container = match class {
                    ValueClass::B1 | ValueClass::L1 => 1,
                    ValueClass::B(bits) | ValueClass::L(bits) => bits,
                    other => panic!("{width} bits: {other:?}"),
                };
                assert!(container >= width && container <= 64, "{width} bits");
                assert!(container == 1 || container == 8 || container / 2 < width);
                let plane_bytes = if container == 1 {
                    1
                } else {
                    container as usize / 8
                };
                let expected = if four_state && container != 1 {
                    2 * plane_bytes
                } else {
                    plane_bytes
                };
                assert_eq!(class.bytes(), expected, "{width} bits");
            }
        }
        assert_eq!(ValueClass::of(1, true).c_type(), "llg_l1_t");
        assert_eq!(ValueClass::of(1, false).c_type(), "llg_b1_t");
        assert_eq!(ValueClass::of(5, true).c_type(), "llg_l8_t");
        assert_eq!(ValueClass::of(9, false).c_type(), "llg_b16_t");
        assert_eq!(ValueClass::of(33, true).c_type(), "llg_l64_t");
        assert_eq!(ValueClass::of(64, false).c_type(), "llg_b64_t");
    }

    #[test]
    fn wide_and_general_classes() {
        assert_eq!(ValueClass::of(0, true), ValueClass::G);
        assert_eq!(ValueClass::of(65, false), ValueClass::Bw(2));
        assert_eq!(ValueClass::of(128, true), ValueClass::Lw(2));
        assert_eq!(ValueClass::of(129, true), ValueClass::Lw(3));
        assert_eq!(
            ValueClass::of(CLASS_WIDE_MAX_BITS, true),
            ValueClass::Lw(64)
        );
        assert_eq!(ValueClass::of(CLASS_WIDE_MAX_BITS + 1, true), ValueClass::G);
        assert_eq!(ValueClass::of(u32::MAX, false), ValueClass::G);
        assert_eq!(ValueClass::Lw(3).bytes(), 32);
        assert_eq!(ValueClass::Bw(3).bytes(), 24);
        assert!(!ValueClass::Lw(3).narrow() && !ValueClass::G.narrow());
    }

    #[test]
    fn the_header_declares_every_class() {
        let header = crate::sim::rt::value_class_header();
        for class in narrow_classes() {
            let name = class.c_type();
            assert!(
                header.contains(&format!("}} {name};")) || header.contains(&format!(" {name};")),
                "class.h lacks {name}"
            );
        }
        assert!(header.contains(&format!(
            "#define LLG_CLASS_WIDE_MAX_BITS {CLASS_WIDE_MAX_BITS}u"
        )));
        assert!(header.contains("#define LLG_CLASS_BW_T(n)"));
        assert!(header.contains("#define LLG_CLASS_LW_T(n)"));
        let asserts = layout_asserts();
        assert!(asserts.contains("sizeof(llg_l16_t) == 4"));
        assert!(asserts.contains("sizeof(llg_b1_t) == 1"));
    }
}
