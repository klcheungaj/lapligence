//! Code placement of the runtime in a model executable
//! ([policy](../rt/readme.md#code-placement)).
//!
//! The scheduler unit marks its per-event functions `LLG_HOT` or `LLG_WARM`
//! (`rt/llg_compiler.h`); both macros expand to nothing, so a mark never
//! changes generated code. The scheduler unit compiles with one section per
//! function ([`RUNTIME_CMAKE`]), which changes no instruction either, and
//! every model project carries [`SCRIPT`], a linker script that [`script`]
//! derives from the marks. [`MODEL_CMAKE`] links with it where the linker
//! takes it.
//!
//! The script places, ahead of the default `.text`: from a page boundary the
//! hot functions, then the warm ones, each from a 64-byte line in source
//! order; from the next page boundary every runtime unit in archive order,
//! each from a 64-byte line, then the rest of the archive (bundled GMP); the
//! model follows from a page boundary. The runtime's cold parts
//! (`.text.unlikely`) go behind `.text`. So a change outside the marked
//! functions moves no marked function, a change to one runtime unit moves
//! the units behind it only by whole cache lines, and no runtime change
//! moves the model's code.

/// File name of the linker script in every generated project.
pub(super) const SCRIPT: &str = "llg_placement.ld";

/// Runtime archive name every project links (`llg_runtime` target).
const ARCHIVE: &str = "libllg_runtime.a";

/// Line and page sizes the script aligns to: the instruction cache line and
/// fetch window of current x86-64 and AArch64 cores, and the smallest page.
const LINE_BYTES: u32 = 64;
const PAGE_BYTES: u32 = 4096;

/// Compile options of the scheduler unit, in both the runtime cache project
/// and a self-contained one: a section per function, so the script can place
/// each marked function. GCC and Clang emit the same instructions with it;
/// MSVC and other compilers take nothing.
pub(super) const RUNTIME_CMAKE: &str = r#"if(CMAKE_C_COMPILER_ID MATCHES "GNU|Clang")
  set_source_files_properties(llg_rt.c PROPERTIES COMPILE_OPTIONS -ffunction-sections)
endif()
"#;

/// Model link setup. The script uses `INSERT`, which GNU ld and lld take on
/// ELF; one test link decides, so a linker without it (gold, mold) links the
/// model with its own layout and says so. Mach-O and PE executables have no
/// such script. A profile-guided build is left to the profile, which groups
/// hot and unlikely code by measured counts.
pub(super) const MODEL_CMAKE: &str = r#"if(CMAKE_EXECUTABLE_FORMAT STREQUAL "ELF" AND CMAKE_C_COMPILER_ID MATCHES "GNU|Clang" AND NOT LLG_MODEL_PGO)
  include(CheckCSourceCompiles)
  set(CMAKE_REQUIRED_LINK_OPTIONS "-Wl,-T,${CMAKE_SOURCE_DIR}/llg_placement.ld")
  check_c_source_compiles("int main(void) { return 0; }" LLG_LINKER_PLACES_CODE)
  unset(CMAKE_REQUIRED_LINK_OPTIONS)
  if(LLG_LINKER_PLACES_CODE)
    target_link_options(sim PRIVATE "-Wl,-T,${CMAKE_SOURCE_DIR}/llg_placement.ld")
  else()
    message(STATUS "llg: the linker takes no INSERT script (llg_placement.ld); the runtime keeps the linker's code layout")
  endif()
endif()
"#;

/// Placement class of a scheduler-unit function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Class {
    Hot,
    Warm,
}

impl Class {
    fn from_token(token: &str) -> Option<Self> {
        match token {
            "LLG_HOT" => Some(Self::Hot),
            "LLG_WARM" => Some(Self::Warm),
            _ => None,
        }
    }
}

/// A marked function definition: its name and class, in source order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Mark<'a> {
    pub(super) name: &'a str,
    pub(super) class: Class,
}

/// A mark that the policy does not allow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum MarkError {
    /// A placement mark on a line that is not a function definition (a
    /// prototype, a comment, an indented line): marks go on definitions.
    NotDefinition { line: usize },
    /// A function marked twice, or with both classes.
    Repeated { name: String },
    /// A mark next to `LLG_OUTLYING` or `LLG_COLD`, which name another
    /// section or class.
    Conflict { name: String, with: &'static str },
}

/// The marked definitions of the flattened scheduler unit, in source order.
pub(super) fn marks(source: &str) -> Result<Vec<Mark<'_>>, MarkError> {
    let mut marks: Vec<Mark<'_>> = Vec::new();
    let mut offset = 0;
    for (index, line) in source.split_inclusive('\n').enumerate() {
        let start = offset;
        offset += line.len();
        let class = line
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .find_map(Class::from_token);
        let Some(class) = class else { continue };
        let not_definition = MarkError::NotDefinition { line: index + 1 };
        let Some(open) = line.find('(') else {
            return Err(not_definition);
        };
        let head = &line[..open];
        if line.starts_with(char::is_whitespace) || head.contains("//") || head.contains("/*") {
            return Err(not_definition);
        }
        let name = head
            .rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .next()
            .unwrap_or("");
        let tokens: Vec<&str> = head.split_whitespace().collect();
        if name.is_empty() || Class::from_token(name).is_some() || !tokens.ends_with(&[name]) {
            return Err(not_definition);
        }
        let rest = &source[start + open..];
        match (rest.find('{'), rest.find(';')) {
            (Some(body), Some(end)) if body < end => {}
            (Some(_), None) => {}
            _ => return Err(not_definition),
        }
        for with in ["LLG_OUTLYING", "LLG_COLD"] {
            if tokens.contains(&with) {
                return Err(MarkError::Conflict {
                    name: name.to_owned(),
                    with,
                });
            }
        }
        if tokens
            .iter()
            .filter(|t| Class::from_token(t).is_some())
            .count()
            != 1
            || marks.iter().any(|mark| mark.name == name)
        {
            return Err(MarkError::Repeated {
                name: name.to_owned(),
            });
        }
        marks.push(Mark { name, class });
    }
    // A prototype's `LLG_OUTLYING` or `LLG_COLD` applies to the definition
    // too: its section or class would take a marked function off its place.
    for line in source.lines() {
        let Some(open) = line.find('(') else { continue };
        let tokens: Vec<&str> = line[..open].split_whitespace().collect();
        let Some(name) = tokens.last() else { continue };
        for with in ["LLG_OUTLYING", "LLG_COLD"] {
            if tokens.contains(&with) && marks.iter().any(|mark| mark.name == *name) {
                return Err(MarkError::Conflict {
                    name: (*name).to_owned(),
                    with,
                });
            }
        }
    }
    Ok(marks)
}

/// The archive member CMake makes of runtime source `name` (`value_gmp/storage.c`
/// becomes `storage.c.o`).
fn member(name: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or(name);
    format!("{base}.o")
}

/// The placement script for the scheduler unit's `marks` and the runtime
/// `units` in archive order.
pub(super) fn script(marks: &[Mark<'_>], units: &[&str]) -> String {
    let mut out = String::from(
        "/* llg code placement (rt/readme.md, \"Code placement\"); generated by llg. */\n\
         SECTIONS\n{\n  .text.llg_cold :\n  {\n",
    );
    out += &format!(
        "    *{ARCHIVE}:*(.text.unlikely .text.unlikely.*)\n  }}\n}}\nINSERT AFTER .text;\n"
    );
    out += &format!(
        "SECTIONS\n{{\n  .text.llg_hot ALIGN({PAGE_BYTES}) : SUBALIGN({LINE_BYTES})\n  {{\n"
    );
    for class in [Class::Hot, Class::Warm] {
        for mark in marks.iter().filter(|mark| mark.class == class) {
            let name = mark.name;
            out += &format!("    *(.text.{name} .text.{name}.*)\n");
        }
    }
    out += &format!("    . = ALIGN({PAGE_BYTES});\n  }}\n  .text.llg_rt :\n  {{\n");
    for unit in units {
        out += &format!(
            "    . = ALIGN({LINE_BYTES});\n    *{ARCHIVE}:{}(.text .text.*)\n",
            member(unit)
        );
    }
    out += &format!(
        "    . = ALIGN({LINE_BYTES});\n    *{ARCHIVE}:*(.text .text.*)\n    . = ALIGN({PAGE_BYTES});\n  }}\n}}\nINSERT BEFORE .text;\n"
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scheduler() -> &'static str {
        crate::sim::rt::runtime_sources().1
    }

    /// Every placement mark of the runtime sits on a function definition of
    /// the scheduler unit, once, with no conflicting attribute; and the
    /// script names each one in source order, hot before warm.
    #[test]
    fn runtime_marks_are_definitions_and_the_script_lists_them_in_order() {
        let marks = marks(scheduler()).expect("placement marks");
        let tokens = scheduler()
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .filter(|token| Class::from_token(token).is_some())
            .count();
        assert_eq!(marks.len(), tokens, "every mark token is a definition mark");
        assert!(marks.iter().any(|mark| mark.class == Class::Hot));
        assert!(marks.iter().any(|mark| mark.class == Class::Warm));
        let script = script(&marks, &["llg_value.c", "value_gmp/storage.c", "llg_rt.c"]);
        let mut at = 0;
        for class in [Class::Hot, Class::Warm] {
            for mark in marks.iter().filter(|mark| mark.class == class) {
                let line = format!("*(.text.{0} .text.{0}.*)", mark.name);
                let found = script[at..].find(&line).unwrap_or_else(|| {
                    panic!("{} out of order in the script", mark.name);
                });
                at += found + line.len();
            }
        }
        let units = script.find(".text.llg_rt :").unwrap();
        assert!(at < units, "marked functions come before the runtime units");
        let value = script.find("libllg_runtime.a:llg_value.c.o(").unwrap();
        let storage = script.find("libllg_runtime.a:storage.c.o(").unwrap();
        let scheduler_unit = script.find("libllg_runtime.a:llg_rt.c.o(").unwrap();
        assert!(units < value && value < storage && storage < scheduler_unit);
    }

    /// The marks expand to nothing, so placement never changes the code the
    /// compiler emits for a marked function.
    #[test]
    fn placement_marks_expand_to_nothing() {
        let header = crate::sim::rt::platform_headers()
            .iter()
            .find(|(name, _)| *name == "llg_compiler.h")
            .map(|(_, text)| *text)
            .expect("llg_compiler.h");
        for mark in ["LLG_HOT", "LLG_WARM"] {
            let defines: Vec<&str> = header
                .lines()
                .filter(|line| line.split_whitespace().take(2).eq(["#define", mark]))
                .collect();
            assert_eq!(defines, [format!("#define {mark}")], "{mark}");
        }
    }

    #[test]
    fn marks_outside_definitions_are_rejected() {
        let ok = "static LLG_HOT int f(int x) {\n    return x;\n}\nLLG_WARM void g(void)\n{\n}\n";
        assert_eq!(
            marks(ok).unwrap(),
            [
                Mark {
                    name: "f",
                    class: Class::Hot
                },
                Mark {
                    name: "g",
                    class: Class::Warm
                }
            ]
        );
        for (source, error) in [
            (
                "static LLG_HOT int f(int x);\n",
                MarkError::NotDefinition { line: 1 },
            ),
            (
                "    static LLG_HOT int f(int x) {}\n",
                MarkError::NotDefinition { line: 1 },
            ),
            ("// LLG_HOT f(\n", MarkError::NotDefinition { line: 1 }),
            (
                "static LLG_HOT LLG_OUTLYING int f(void) {}\n",
                MarkError::Conflict {
                    name: "f".into(),
                    with: "LLG_OUTLYING",
                },
            ),
            (
                "static LLG_OUTLYING int f(void);\nstatic LLG_HOT int f(void) {}\n",
                MarkError::Conflict {
                    name: "f".into(),
                    with: "LLG_OUTLYING",
                },
            ),
            (
                "static LLG_HOT int f(void) {}\nstatic LLG_WARM int f(void) {}\n",
                MarkError::Repeated { name: "f".into() },
            ),
        ] {
            assert_eq!(marks(source), Err(error), "{source}");
        }
    }

    #[test]
    fn members_are_cmake_object_names() {
        assert_eq!(member("llg_rt.c"), "llg_rt.c.o");
        assert_eq!(member("value_gmp/storage.c"), "storage.c.o");
    }
}
