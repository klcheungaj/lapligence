//! Native expression owners use the same unwind stack as packed temporaries.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NativeKind {
    String,
    Chandle,
    Process,
}

impl NativeKind {
    pub(super) fn c_type(self) -> &'static str {
        match self {
            Self::String => "llg_string_t",
            Self::Chandle => "void*",
            Self::Process => "llg_process_handle_t*",
        }
    }
    fn destructor(self) -> &'static str {
        match self {
            Self::String => "llg_owned_string_drop",
            // Collector roots recognise automatic handle cells by this tag.
            Self::Chandle => "llg_gc_handle_cell_drop",
            Self::Process => "llg_owned_process_drop",
        }
    }
}

#[derive(Clone)]
pub(super) struct NativeBinding {
    pub(super) address: String,
    pub(super) kind: NativeKind,
    pub(super) automatic: bool,
}

#[must_use]
pub(super) struct NativeValue {
    pub(super) address: String,
    pub(super) scope: String,
    pub(super) kind: NativeKind,
    /// The pooled scope and pointer of a temporary (`pooled.rs`), released
    /// by `Frame::native_discard`.
    pooled: [Option<usize>; 2],
}
impl NativeValue {
    pub(super) fn code(&self) -> String {
        format!("*({})", self.address)
    }
    pub(super) fn take_string(&self) -> String {
        format!("llg_string_take({})", self.address)
    }
}

/// Destructor helpers every whole model defines, as (name, body) pairs. Most
/// models reference only some of them, so `helpers_used` marks each one
/// intentionally used; keep both derived from this list.
const DROP_HELPERS: [(&str, &str); 3] = [
    (
        "llg_owned_string_drop",
        "llg_string_destroy((llg_string_t*)p);",
    ),
    (
        "llg_owned_process_drop",
        "llg_process_release(*(llg_process_handle_t**)p);",
    ),
    (
        "llg_owned_frame_drop",
        "llg_frame_release(*(llg_frame_t**)p);",
    ),
];

pub(in crate::sim::emit_c) fn helpers(out: &mut String) {
    for (name, body) in DROP_HELPERS {
        out.push_str(&format!("static void {name}(void* p) {{ {body} }}\n"));
    }
    out.push('\n');
}

/// A statement for `llg_model_start` that references every drop helper, so
/// compilers that diagnose unused static functions accept models that need
/// none of them.
pub(in crate::sim::emit_c) fn helpers_used() -> String {
    let mut line = String::from("   ");
    for (name, _) in DROP_HELPERS {
        line.push_str(&format!(" (void){name};"));
    }
    line.push('\n');
    line
}

impl Frame<'_, '_> {
    pub(super) fn native_reserve(&mut self, kind: NativeKind) -> NativeValue {
        let ty = kind.c_type();
        let scope = self.declare(
            "llg_value_scope_t*",
            "native_scope",
            format!(
                "llg_value_scope_begin_object(sizeof({ty}), {})",
                kind.destructor()
            ),
        );
        let pointer = self.declare(
            &format!("{ty}*"),
            "native",
            format!("({ty}*)llg_value_scope_object({scope})"),
        );
        NativeValue {
            address: pointer,
            scope,
            kind,
            pooled: [None; 2],
        }
    }
    /// A string temporary's scope and pointer come from the pools: a body of
    /// many string operations then holds as many of them as are live at once.
    pub(super) fn native_temporary(&mut self, kind: NativeKind) -> NativeValue {
        if kind != NativeKind::String {
            return self.native_reserve(kind);
        }
        let ty = kind.c_type();
        let (scope_id, scope) = self.pooled_or_declared(
            Pooled::Scope,
            "native_scope",
            format!(
                "llg_value_scope_begin_object(sizeof({ty}), {})",
                kind.destructor()
            ),
            true,
        );
        let (pointer_id, pointer) = self.pooled_or_declared(
            Pooled::String,
            "native",
            format!("({ty}*)llg_value_scope_object({scope})"),
            true,
        );
        NativeValue {
            address: pointer,
            scope,
            kind,
            pooled: [scope_id, pointer_id],
        }
    }
    pub(super) fn native_value(&mut self, kind: NativeKind, code: String) -> NativeValue {
        let value = self.native_temporary(kind);
        if kind == NativeKind::String {
            // Reserved objects are zero-initialized empty strings.
            if code != "(llg_string_t){0}" {
                self.line(super::super::destinations::assign_string(
                    &value.address,
                    &code,
                ));
            }
        } else {
            self.line(format!("{} = {code};", value.code()));
        }
        value
    }
    pub(super) fn native_discard(&mut self, value: NativeValue) {
        self.line(format!("llg_value_scope_end({});", value.scope));
        for id in value.pooled.into_iter().flatten() {
            self.release_pooled(id);
        }
    }
    pub(super) fn native_local(&mut self, name: &str, kind: NativeKind) -> NativeBinding {
        let address = if self.cell_eligibility.permits(name) {
            self.frame_cell(kind.c_type(), Some(kind.destructor()))
        } else {
            let address = self.native_reserve(kind).address;
            self.check_native_use(&address);
            address
        };
        let binding = NativeBinding {
            address,
            kind,
            automatic: true,
        };
        self.native_bindings.insert(name, binding.clone());
        binding
    }
    /// Bind `name` to existing native storage at `address`.
    pub(super) fn bind_native(&mut self, name: &str, address: String, kind: NativeKind) {
        self.native_bindings.insert(
            name,
            NativeBinding {
                address,
                kind,
                automatic: true,
            },
        );
    }
    /// The kind of the innermost native binding named `name`, if any.
    pub(super) fn bound_native_kind(&self, name: &str) -> Option<NativeKind> {
        self.native_bindings.get(name).map(|binding| binding.kind)
    }
    pub(super) fn native_lookup(
        &mut self,
        name: &str,
        kind: NativeKind,
    ) -> Result<NativeBinding, String> {
        if let Some(binding) = self.native_access_binding(name, kind)? {
            return Ok(binding);
        }
        if let Some(address) = name.strip_prefix('*') {
            return self.native_address(address, kind);
        }
        if let Some(binding) = self.native_bindings.get(name) {
            if binding.kind != kind {
                return Err(format!("native type mismatch for {name}"));
            }
            return Ok(binding.clone());
        }
        let object = self
            .ctx
            .model
            .objects
            .iter()
            .find(|object| object.c_name == name);
        let matches = object.is_some_and(|object| {
            matches!(
                (object.ty, kind),
                (IrObjectType::String, NativeKind::String)
                    | (
                        IrObjectType::Chandle | IrObjectType::Semaphore,
                        NativeKind::Chandle
                    )
                    | (IrObjectType::Process, NativeKind::Process)
            )
        });
        let string_local = kind == NativeKind::String
            && self.ctx.model.funcs.iter().any(|function| {
                function
                    .locals
                    .iter()
                    .any(|local| local.string && local.c_name() == name)
            });
        if matches || string_local {
            return Ok(NativeBinding {
                address: format!("&{name}"),
                kind,
                automatic: false,
            });
        }
        Err(pending(&format!("unresolved native storage {name}")))
    }
    /// Whether `address` (`&name` or a ref-formal slot) names counted
    /// process-handle storage rather than a plain handle slot.
    pub(super) fn is_process_slot(&mut self, address: &str) -> bool {
        self.native_address(address, NativeKind::Process).is_ok()
    }

    pub(super) fn native_address(
        &mut self,
        address: &str,
        kind: NativeKind,
    ) -> Result<NativeBinding, String> {
        if let Some(name) = address.strip_prefix('&') {
            return self.native_lookup(name, kind);
        }
        if let Some(function) = self.formal_function() {
            for (index, formal) in function.formals.iter().enumerate() {
                // A `ref` process formal is a chandle slot bound to the
                // caller's counted process-handle storage.
                if formal.chandle
                    && kind == NativeKind::Process
                    && formal.is_ref()
                    && address == format!("r{index}")
                {
                    return Ok(NativeBinding {
                        address: format!("((llg_process_handle_t**){address})"),
                        kind,
                        automatic: true,
                    });
                }
                let expected = if formal.string {
                    NativeKind::String
                } else {
                    NativeKind::Chandle
                };
                if (formal.string || formal.chandle)
                    && expected == kind
                    && ((formal.is_out && address == format!("o{index}"))
                        || (formal.is_ref() && address == format!("r{index}")))
                {
                    return Ok(NativeBinding {
                        address: address.to_owned(),
                        kind,
                        automatic: true,
                    });
                }
            }
        }
        Err(pending(&format!("opaque native address {address}")))
    }
}
