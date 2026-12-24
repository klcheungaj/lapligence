//! Functions.

use super::*;

/// The C parameter list of a lowered non-coroutine function: outputs first
/// (`o{formal idx}`), then inputs (`a{formal idx}`), the recursion depth and,
/// for a packed result, the caller's destination `_llg_result`.
pub(super) fn func_params(f: &IrFunc) -> String {
    func_param_fields(f)
        .into_iter()
        .map(|(ty, name)| format!("{ty} {name}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Whether a function returns a packed value through `_llg_result`.
///
/// A returned `sv4_t` travels through a caller stack temporary at every call
/// site on all supported ABIs, so non-coroutine functions write their packed
/// result into an initialized caller-owned destination instead, and borrow
/// packed inputs by address (see `emit_c::destinations`).
pub(super) fn packed_result(f: &IrFunc) -> bool {
    !f.ret_string && !f.ret_chandle && matches!(f.ret, Some(IrType::Packed { .. }))
}

/// Typed C parameters of a non-coroutine function; see [`func_params`].
pub(super) fn func_param_fields(f: &IrFunc) -> Vec<(String, String)> {
    let mut params = frame_param_fields(f)
        .into_iter()
        .map(|(ty, name)| {
            if ty == "sv4_t" {
                ("const sv4_t*".to_owned(), name)
            } else {
                (ty, name)
            }
        })
        .collect::<Vec<_>>();
    if f.rand_feed.is_some() {
        // A feed's temporaries are its caller's (see `rand_feed_temps`),
        // passed before the recursion depth.
        let depth = params.len() - 1;
        params.insert(depth, ("sv4_t*".to_owned(), "_llg_t".to_owned()));
    }
    if packed_result(f) {
        params.push(("sv4_t*".to_owned(), "_llg_result".to_owned()));
    }
    params
}

/// Argument names forwarding every parameter of [`func_params`] unchanged.
pub(super) fn func_param_names(f: &IrFunc) -> String {
    func_param_fields(f)
        .into_iter()
        .map(|(_, name)| name)
        .collect::<Vec<_>>()
        .join(", ")
}

/// One `void*` parameter per companion container of a native formal, named
/// after the value's parameter (SIM-007).
fn native_companion_params(
    form: &crate::sim::ir::IrFormal,
    parameter: &str,
) -> Vec<(String, String)> {
    (0..form.native_companions.len())
        .map(|position| {
            (
                "void*".to_owned(),
                native_companion_param(parameter, position),
            )
        })
        .collect()
}

/// C parameter naming companion `position` of native formal `parameter`.
pub(in crate::sim::emit_c) fn native_companion_param(parameter: &str, position: usize) -> String {
    format!("{parameter}_c{position}")
}

/// C parameter naming the change marker of handle `ref` formal `index`.
pub(in crate::sim::emit_c) fn handle_marker_param(index: usize) -> String {
    format!("d{index}")
}

/// The C constant naming how many of its caller's temporaries randomize
/// feed function `f` uses (`IrFunc::rand_feed`). A plain-form feed has no
/// temporary scope of its own: every caller passes the address of that many
/// free slots of its own temporaries (`_llg_t`), as an outlined run does,
/// and sizes its temporary scope to cover them. A feed in coroutine form
/// (recursive) keeps its own scope, so its constant is 0.
pub(in crate::sim::emit_c) fn rand_feed_temps(f: &IrFunc) -> String {
    format!("{}_temps", f.c_name)
}

/// The C helper a frame that lends temporaries to feeds sizes its temporary
/// scope with: `count` slots, raised to cover the run of a feed's `temps`
/// slots from `first`. A run covers at least one slot, so `_llg_t` is never
/// null where a call offsets it (a feed in coroutine form uses no slots).
pub(in crate::sim::emit_c) const RAND_FEED_COVER: &str = "static size_t llg_rand_feed_cover(size_t count, size_t first, size_t temps) {\n    size_t end = first + (temps ? temps : 1u);\n    return count > end ? count : end;\n}\n";

/// Position of the site index among the C arguments of a plain-form feed
/// call (`_this`, the status address, the site; see [`frame_param_fields`]);
/// one less for a feed without a receiver.
/// The site is the call's own identity, so instance-body sharing makes it a
/// per-instance operand.
pub(in crate::sim::emit_c) const RAND_FEED_SITE_ARGUMENT: usize = 2;

/// Coroutine argument fields stored in the callee frame by the caller. Packed
/// inputs are descriptor borrows copied into the callee's own owners at entry.
/// A randomize feed's site index is a constant at every call, so it travels
/// as a `uint32_t` (`crate::sim::ir::RAND_FEED_SITE`).
pub(super) fn frame_param_fields(f: &IrFunc) -> Vec<(String, String)> {
    let mut params = Vec::new();
    if f.receiver_class.is_some() {
        params.push(("void *".to_owned(), "_this".to_owned()));
    }
    for (idx, form) in f.formals.iter().enumerate() {
        if f.rand_feed.is_some() && idx == crate::sim::ir::RAND_FEED_STATUS {
            // A feed names its own parameters apart from its caller's
            // formals (`crate::sim::ir::RAND_FEED_STATUS_PARAM`).
            params.push((
                "sv4_t*".to_owned(),
                crate::sim::ir::RAND_FEED_STATUS_PARAM.to_owned(),
            ));
            continue;
        }
        if form.container.is_some() && form.is_address() {
            params.push(("void*".to_owned(), format!("o{idx}")));
        } else if form.native_value.is_some() && form.is_address() {
            params.push(("llg_value_t*".to_owned(), format!("o{idx}")));
            params.extend(native_companion_params(form, &format!("o{idx}")));
            if form.record_marker {
                params.push(("sv4_t*".to_owned(), handle_marker_param(idx)));
            }
        } else if form.real_array.is_some() && form.is_address() {
            params.push((
                "double*".to_owned(),
                format!("{}{idx}", if form.is_ref() { "r" } else { "o" }),
            ));
        } else if form.fixed_array.is_some() && form.is_address() {
            params.push((
                "llg_fixed_array_t*".to_owned(),
                format!("{}{idx}", if form.is_ref() { "r" } else { "o" }),
            ));
        } else if form.event && form.is_address() {
            // The caller's handle storage (see `IrCallArg::EventAddr`).
            params.push((
                "llg_event_t*".to_owned(),
                format!("{}{idx}", if form.is_ref() { "r" } else { "o" }),
            ));
            if form.event_marker {
                params.push(("sv4_t*".to_owned(), handle_marker_param(idx)));
            }
        } else if form.is_ref() {
            if form.string {
                let qualifier = if form.is_const_ref() { "const " } else { "" };
                params.push((format!("{qualifier}llg_string_t*"), format!("r{idx}")));
            } else if form.chandle {
                let ty = if form.is_const_ref() {
                    "void * const*"
                } else {
                    "void **"
                };
                params.push((ty.to_owned(), format!("r{idx}")));
                // The actual's change marker (NULL for storage no other
                // process can observe): stores through the formal publish it
                // at once and waits on the formal observe it (SV 13.5.2).
                params.push(("sv4_t*".to_owned(), handle_marker_param(idx)));
            } else if form.real {
                // A real reference borrows the actual's numeric cell; writes
                // publish through `llg_ba_d` on that address.
                let qualifier = if form.is_const_ref() { "const " } else { "" };
                params.push((format!("{qualifier}double*"), format!("r{idx}")));
            } else {
                let qualifier = if form.is_const_ref() { "const " } else { "" };
                params.push((format!("{qualifier}llg_ref_t*"), format!("r{idx}")));
            }
        } else if form.is_out {
            params.push((
                format!(
                    "{}*",
                    if form.string {
                        "llg_string_t"
                    } else if form.chandle {
                        "void *"
                    } else if form.real {
                        "double"
                    } else {
                        "sv4_t"
                    }
                ),
                format!("o{idx}"),
            ));
        }
    }
    for (idx, form) in f.formals.iter().enumerate() {
        if f.rand_feed.is_some() && idx == crate::sim::ir::RAND_FEED_SITE {
            params.push((
                "uint32_t".to_owned(),
                crate::sim::ir::RAND_FEED_SITE_PARAM.to_owned(),
            ));
            continue;
        }
        if !form.is_address() {
            let companions = native_companion_params(form, &format!("a{idx}"));
            params.push((
                (if form.container.is_some() {
                    "void*"
                } else if form.native_value.is_some() {
                    "llg_value_t*"
                } else if form.real_array.is_some() {
                    "double*"
                } else if form.fixed_array.is_some() {
                    "llg_fixed_array_t*"
                } else if form.string {
                    "llg_string_t"
                } else if form.event {
                    "llg_event_t"
                } else if form.chandle {
                    "void *"
                } else if form.real {
                    "double"
                } else {
                    "sv4_t"
                })
                .to_owned(),
                format!("a{idx}"),
            ));
            params.extend(companions);
        }
    }
    // The caller storage a feed lowered in its caller's scope borrows, in
    // capture order (`IrCallerFrame::captures`).
    for capture in f.caller_frame.iter().flat_map(|frame| frame.captures()) {
        params.push((
            caller_capture_type(capture).to_owned(),
            caller_capture_param(capture.storage().slot()),
        ));
    }
    params.push(("int32_t".to_owned(), "depth".to_owned()));
    params
}

/// C parameter of a feed lowered in its caller's scope that holds the
/// caller storage borrowed in capture slot `slot`.
pub(in crate::sim::emit_c) fn caller_capture_param(slot: u32) -> String {
    format!("_llg_c{slot}")
}

/// C type of the parameter of borrowed caller capture `capture`: the
/// address of the caller's packed or real cell, string or handle cell, or
/// record; a container's, an array's or a `ref`/output formal's parameter
/// travels as `void*`, cast back where the feed binds it.
fn caller_capture_type(capture: &crate::sim::ir::IrCapture) -> &'static str {
    match capture.storage().kind() {
        crate::sim::ir::StorageKind::Packed => "sv4_t*",
        crate::sim::ir::StorageKind::Real => "double*",
        crate::sim::ir::StorageKind::String => "llg_string_t*",
        crate::sim::ir::StorageKind::Native => "llg_value_t*",
        crate::sim::ir::StorageKind::Opaque
            if matches!(
                capture.initial().kind(),
                crate::sim::ir::IrExprKind::LocalRead(_)
            ) =>
        {
            "void**"
        }
        crate::sim::ir::StorageKind::Opaque
        | crate::sim::ir::StorageKind::Container
        | crate::sim::ir::StorageKind::Array
        | crate::sim::ir::StorageKind::Event => "void*",
    }
}

/// Every subroutine is `LLG_MAYBE_UNUSED`, since a call may never reach one: a
/// `(void)` reference instead would export it from a split model's unit.
pub(super) fn func_prototype(f: &IrFunc) -> Result<String, String> {
    if f.dpi_import().is_some() {
        let mut out = dpi_external_prototype(f)?;
        out.push_str(&format!(
            "static LLG_MAYBE_UNUSED {} {}({});\n",
            internal_return_type(f),
            f.c_name,
            func_params(f)
        ));
        return Ok(out);
    }
    let ret_t = if f.ret_string {
        "llg_string_t"
    } else if f.ret_chandle {
        "void *"
    } else if matches!(f.ret, Some(IrType::Real { .. })) {
        "double"
    } else {
        "void"
    };
    Ok(format!(
        "static LLG_MAYBE_UNUSED {ret_t} {}({});\n",
        f.c_name,
        func_params(f)
    ))
}
