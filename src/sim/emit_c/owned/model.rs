//! Ownership-safe procedures and model lifetime boundaries.
use super::native::{NativeBinding, NativeKind};
use super::*;
use crate::sim::execution::{
    CoroutineId, ExecutionAnalysis, ExecutionModel, ExecutionProcess, ExecutionTerminator,
    TriggerPlan,
};
use crate::sim::ir::{IrVpiAutoStorage, IrVpiAutomatic};
use crate::sim::located::locate_at_origin;
use std::collections::BTreeMap;

type ProcessBody = (
    String,
    Option<super::super::frame_layout::FrameLayout>,
    super::net_batches::ProcessTables,
);
type CoroutineProcessBody = (
    String,
    super::super::frame_layout::FrameLayout,
    super::net_batches::ProcessTables,
);

mod callbacks;
mod initialization;
mod lifecycle;
mod redrive;
pub(in crate::sim::emit_c) use initialization::storage_lifecycle;
pub(in crate::sim::emit_c) use lifecycle::{main, CombMembers, SharedSpawns, SpawnClass};
pub(in crate::sim::emit_c) use redrive::{
    redrive_function, redrive_sources, redrive_tables, ProcessRow, RedriveWaker,
};

/// A template definition no call reaches directly: each call selects a
/// specialization for its actuals (open-array DPI imports and tasks waiting on
/// a native record `ref` formal).
pub(in crate::sim::emit_c) fn inline_template(function: &IrFunc) -> bool {
    function.is_inline_expanded()
}

pub(in crate::sim::emit_c) fn persistent_returns(model: &IrModel, out: &mut String) {
    for (index, function) in model.funcs.iter().enumerate() {
        if !function.automatic {
            if function.ret_string || function.ret_chandle {
                out.push_str(&format!(
                    "static {} _llg_native_ret_{index} = {{0}};\n",
                    if function.ret_string {
                        "llg_string_t"
                    } else {
                        "void*"
                    }
                ));
            }
            if let Some(ty) = function.ret.filter(|_| function.return_signal.is_none()) {
                out.push_str(&format!(
                    "static {} _llg_ret_{index} = {};\n",
                    if ty.width() == 0 { "double" } else { "sv4_t" },
                    if ty.width() == 0 { "0.0" } else { "SV4_EMPTY" }
                ));
            }
        }
    }
}

/// A plain subprogram's C source, and for a randomize feed function the
/// number of its callers' temporaries it uses (`model::rand_feed_temps`).
/// A plain function. `active_locals`: `Frame::active_locals` (a function only
/// members run, `execution::MemberFunctions`).
pub(in crate::sim::emit_c) fn function<'a, 'm>(
    ctx: &'a RCtx<'m>,
    function: &IrFunc,
    names: &'a StorageNames<'m>,
    outline: bool,
    active_locals: bool,
) -> Result<(String, usize), String> {
    let mut frame = Frame::new(ctx);
    frame.storage_names = Some(names);
    frame.active_locals = active_locals;
    if outline {
        frame.enable_outlining(&function.c_name, true);
    }
    render_function(ctx, function, frame, false)
        .map(|(source, _, _, temps)| (source, temps))
        .map_err(|error| locate_at_origin(function.origin(), error))
}

/// A recursive subprogram's coroutine `<fn>_co` followed by its plain-ABI
/// entry `<fn>`, which runs the coroutine on a synchronous driver. Returns
/// the source, the frame layout and the number of resume points.
pub(in crate::sim::emit_c) fn recursive_function<'a, 'm>(
    ctx: &'a RCtx<'m>,
    function: &IrFunc,
    function_index: usize,
    analysis: &ExecutionAnalysis,
    names: &'a StorageNames<'m>,
) -> Result<(String, super::super::frame_layout::FrameLayout, usize), String> {
    recursive_function_unlocated(ctx, function, function_index, analysis, names)
        .map_err(|error| locate_at_origin(function.origin(), error))
}

fn recursive_function_unlocated<'a, 'm>(
    ctx: &'a RCtx<'m>,
    function: &IrFunc,
    function_index: usize,
    analysis: &ExecutionAnalysis,
    names: &'a StorageNames<'m>,
) -> Result<(String, super::super::frame_layout::FrameLayout, usize), String> {
    let mut frame = Frame::new_recursive(ctx, analysis, function_index)?;
    frame.storage_names = Some(names);
    for (ty, name) in super::super::model::owned_frame_param_fields(function) {
        frame.frame_field(&ty, &name)?;
    }
    if let Some((ty, name)) = super::super::model::recursive_result_field(function) {
        frame.frame_field(&ty, &name)?;
    }
    let (mut source, layout, sites, _) = render_function(ctx, function, frame, true)?;
    source.push_str(&recursive_entry(function));
    Ok((
        source,
        layout.ok_or_else(|| "recursive function has no frame layout".to_owned())?,
        sites,
    ))
}

/// Plain-ABI entry of a recursive subprogram: copy the parameters into a
/// fresh arena frame and run the coroutine to completion. Every caller
/// outside the subprogram's component, including dispatch and DPI export
/// wrappers, keeps calling this unchanged signature.
fn recursive_entry(function: &IrFunc) -> String {
    let name = &function.c_name;
    let frame_type = format!("{name}_co_frame_t");
    let return_type = super::super::model::owned_function_return_type(function);
    let mut out = format!(
        "static {return_type} {name}({}) {{\n    llg_co_sync_t _llg_sync;\n    {frame_type}* _llg_callee = ({frame_type}*)llg_co_sync_begin(&_llg_sync, &{name}_co_desc, NULL);\n",
        super::super::model::owned_func_params(function)
    );
    if function.rand_feed.is_some() {
        // The coroutine keeps its own temporaries; the run its caller lent
        // (`model::rand_feed_temps`, 0 slots here) goes unused.
        out.push_str("    (void)_llg_t;\n");
    }
    for (ty, field) in super::super::model::owned_frame_param_fields(function) {
        let value = if ty == "sv4_t" {
            format!("*{field}")
        } else {
            field.clone()
        };
        out.push_str(&format!("    _llg_callee->{field} = {value};\n"));
    }
    let returned = match super::super::model::recursive_result_field(function) {
        Some(_) if super::super::model::owned_packed_result(function) => {
            out.push_str("    _llg_callee->_llg_result = _llg_result;\n");
            false
        }
        Some(_) => {
            let initial = if function.ret_string {
                "{0}"
            } else if function.ret_chandle {
                "NULL"
            } else {
                "0.0"
            };
            out.push_str(&format!(
                "    {return_type} _llg_returned = {initial};\n    _llg_callee->_llg_result = &_llg_returned;\n"
            ));
            true
        }
        None => false,
    };
    out.push_str("    (void)llg_co_sync_run(&_llg_sync);\n");
    if returned {
        out.push_str("    return _llg_returned;\n");
    }
    out.push_str("}\n");
    out
}

pub(in crate::sim::emit_c) fn coroutine_function<'a, 'm>(
    ctx: &'a RCtx<'m>,
    function: &IrFunc,
    function_index: usize,
    analysis: &ExecutionAnalysis,
    frame_upper_bounds: &BTreeMap<usize, usize>,
    names: &'a StorageNames<'m>,
    outline: bool,
) -> Result<(String, super::super::frame_layout::FrameLayout), String> {
    coroutine_function_unlocated(
        ctx,
        function,
        function_index,
        analysis,
        frame_upper_bounds,
        names,
        outline,
    )
    .map_err(|error| locate_at_origin(function.origin(), error))
}

fn coroutine_function_unlocated<'a, 'm>(
    ctx: &'a RCtx<'m>,
    function: &IrFunc,
    function_index: usize,
    analysis: &ExecutionAnalysis,
    frame_upper_bounds: &BTreeMap<usize, usize>,
    names: &'a StorageNames<'m>,
    outline: bool,
) -> Result<(String, super::super::frame_layout::FrameLayout), String> {
    let mut frame = Frame::new_coframe(
        ctx,
        analysis,
        CoroutineId::Function(function_index),
        frame_upper_bounds,
    )?;
    frame.storage_names = Some(names);
    if outline {
        frame.enable_outlining(&function.c_name, true);
    }
    for (ty, name) in super::super::model::owned_frame_param_fields(function) {
        frame.frame_field(&ty, &name)?;
    }
    let (source, layout, _, _) = render_function(ctx, function, frame, true)?;
    Ok((
        source,
        layout.ok_or_else(|| "coroutine function has no frame layout".to_owned())?,
    ))
}

/// The full name a VPI frame of `function` reports, for models built with the
/// VPI catalog; `None` elsewhere, which keeps their bodies unchanged.
/// A class method, static or not, is named as its class item is
/// (`tb.C::m`, decision A19-D36) when one class definition has the method's
/// class name; only class methods have diagnostic names with `::`.
pub(super) fn vpi_frame_name(ctx: &RCtx<'_>, function: &IrFunc) -> Option<String> {
    if !ctx.model.vpi_catalog || function.inline_expanded {
        return None;
    }
    let name = function.diagnostic_name.as_deref()?;
    let method = name.rsplit_once("::");
    if let Some((class, method)) = method {
        let mut defns = ctx
            .model
            .vpi_dynamic()
            .classes
            .iter()
            .filter(|defn| defn.name == class);
        if let (Some(defn), None) = (defns.next(), defns.next()) {
            return Some(format!("{}::{method}", defn.full_name));
        }
    }
    Some(name.to_owned())
}

/// Whether a VPI frame of `function` lists automatic variables: an
/// automatic task or function with a frame in a catalog model.
fn has_vpi_automatics(model: &IrModel, function: &IrFunc) -> bool {
    model.vpi_catalog
        && !function.inline_expanded
        && function.dpi.is_none()
        && function.diagnostic_name.is_some()
        && function.automatic
        && !function.vpi_automatics.is_empty()
}

/// What an activation's address array holds for one automatic.
#[derive(Clone, Copy, PartialEq)]
enum VpiAutoAccess {
    /// The variable's own storage, of its value shape (for a fixed-size
    /// array or an unpacked structure: its packed image).
    Cell,
    /// A packed `ref` formal's descriptor (`llg_ref_t*`).
    Ref,
    /// The `double` cells of a fixed-size real array.
    Reals,
    /// The `llg_fixed_array_t` of a fixed-size activation array of packed
    /// cells.
    Fixed,
    /// Nothing: the variable is listed without a value.
    None,
}

fn vpi_auto_access(
    model: &IrModel,
    function: &IrFunc,
    automatic: &IrVpiAutomatic,
) -> VpiAutoAccess {
    match &automatic.storage {
        IrVpiAutoStorage::Unstored => VpiAutoAccess::None,
        IrVpiAutoStorage::Array(array) => match model.arrays.get(*array) {
            Some(array) if array.real => VpiAutoAccess::Reals,
            Some(array) if array.activation => VpiAutoAccess::Fixed,
            _ => VpiAutoAccess::None,
        },
        IrVpiAutoStorage::Formal(position) => {
            let Some(formal) = function.formals.get(*position) else {
                return VpiAutoAccess::None;
            };
            let packed = !formal.string
                && !formal.chandle
                && !formal.real
                && !formal.event
                && formal.container.is_none()
                && formal.native_value.is_none()
                && formal.fixed_array.is_none()
                && formal.real_array.is_none();
            if formal.real_array.is_some() {
                // By value, by `ref` or as an output: the callee's `double*`.
                VpiAutoAccess::Reals
            } else if formal.is_ref() {
                if packed {
                    VpiAutoAccess::Ref
                } else if (formal.string || formal.real || formal.chandle)
                    && formal.native_value.is_none()
                    && formal.fixed_array.is_none()
                    || formal.container.is_some()
                {
                    // A string, real or chandle `ref` is a pointer to its
                    // actual's own cell, and a container `ref` the actual's
                    // container, which the value shape reads and writes
                    // directly.
                    VpiAutoAccess::Cell
                } else {
                    VpiAutoAccess::None
                }
            } else if formal.native_value.is_some() || formal.fixed_array.is_some() {
                VpiAutoAccess::None
            } else {
                VpiAutoAccess::Cell
            }
        }
        _ => VpiAutoAccess::Cell,
    }
}

/// Whether `automatic` is a fixed-size unpacked array or an unpacked
/// structure or union kept as one value without a VPI value shape: its
/// storage, when it has one, is a packed image (or real cells) whose parts
/// VPI reads by the declared typespec.
fn vpi_auto_aggregate(model: &IrModel, automatic: &IrVpiAutomatic) -> bool {
    automatic.shape.is_none()
        && (automatic.array_type.is_some()
            || automatic
                .typespec
                .and_then(|typespec| model.vpi_typespecs.get(typespec))
                .is_some_and(|typespec| {
                    matches!(
                        typespec.kind,
                        crate::sim::ir::IrVpiTypespecKind::Struct
                            | crate::sim::ir::IrVpiTypespecKind::Union
                    )
                }))
}

/// The descriptor rows of `function`'s automatics (`llg_vpi_auto_t`, 37.39
/// detail 1).
fn vpi_automatic_rows(function: &IrFunc, model: &IrModel) -> String {
    let mut rows = String::new();
    for automatic in &function.vpi_automatics {
        let type_code = match automatic
            .shape
            .and_then(|shape| model.vpi_dynamic.shapes.get(shape))
        {
            Some(shape) => shape.c_type(),
            None if automatic.array_type.is_some() => "vpiArrayVar",
            // An unpacked structure or union, listed without a value.
            None => match automatic
                .typespec
                .and_then(|typespec| model.vpi_typespecs.get(typespec))
                .map(|typespec| typespec.kind)
            {
                Some(crate::sim::ir::IrVpiTypespecKind::Struct) => "vpiStructVar",
                Some(crate::sim::ir::IrVpiTypespecKind::Union) => "vpiUnionVar",
                _ => "vpiUndefined",
            },
        };
        let mut flags = Vec::new();
        if matches!(
            automatic.storage,
            IrVpiAutoStorage::Local(_)
                | IrVpiAutoStorage::Container(_)
                | IrVpiAutoStorage::NativeValue(_)
        ) {
            flags.push("LLG_VPI_AUTO_LOCAL");
        }
        let access = vpi_auto_access(model, function, automatic);
        // A container's storage is no image, even without a value shape.
        let container = match &automatic.storage {
            IrVpiAutoStorage::Container(_) => true,
            IrVpiAutoStorage::Formal(position) => function
                .formals
                .get(*position)
                .is_some_and(|formal| formal.container.is_some()),
            _ => false,
        };
        let aggregate = !container && vpi_auto_aggregate(model, automatic);
        match access {
            VpiAutoAccess::Cell => {}
            VpiAutoAccess::Ref => flags.push("LLG_VPI_AUTO_REF"),
            VpiAutoAccess::Reals | VpiAutoAccess::Fixed => {}
            VpiAutoAccess::None => flags.push("LLG_VPI_AUTO_NO_VALUE"),
        }
        // A fixed-size array's row carries its element shape instead of a
        // value shape (it has none, 37.17 detail 11).
        let mut shape = automatic.shape;
        if aggregate {
            match access {
                VpiAutoAccess::Cell | VpiAutoAccess::Ref => flags.push("LLG_VPI_AUTO_IMAGE"),
                VpiAutoAccess::Reals => flags.push("LLG_VPI_AUTO_REALS"),
                VpiAutoAccess::Fixed => flags.push("LLG_VPI_AUTO_FIXED"),
                VpiAutoAccess::None => {}
            }
            if access != VpiAutoAccess::None && automatic.array_type.is_some() {
                shape = automatic.element;
            }
        }
        if automatic.signed {
            flags.push("LLG_VPI_AUTO_SIGNED");
        }
        if automatic.block {
            flags.push("LLG_VPI_AUTO_BLOCK");
        }
        rows.push_str(&format!(
            "    {{ {}, {type_code}, {}u, {}u, {}u, {}u, {}, {} }},\n",
            c_string_literal(&automatic.name),
            automatic.line,
            shape.map_or(0, |shape| shape + 1),
            automatic.typespec.map_or(0, |typespec| typespec + 1),
            automatic.size,
            automatic.array_type.unwrap_or("0"),
            if flags.is_empty() {
                "0u".to_owned()
            } else {
                flags.join(" | ")
            }
        ));
    }
    rows
}

/// The name of the descriptor table with `rows`: one table per distinct
/// content, so every instance of a subprogram names the same table and
/// instance sharing still merges their bodies.
fn vpi_automatic_table(rows: &str) -> String {
    let hash = rows.bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    format!("llg_vpi_autos_{hash:016x}")
}

/// The automatic-variable descriptor tables of every VPI frame, once each.
pub(in crate::sim::emit_c) fn vpi_automatic_tables(model: &IrModel, out: &mut String) {
    let mut tables = BTreeMap::new();
    for function in model.funcs.iter().filter(|f| has_vpi_automatics(model, f)) {
        let rows = vpi_automatic_rows(function, model);
        tables.entry(vpi_automatic_table(&rows)).or_insert(rows);
    }
    for (name, rows) in tables {
        // The row with a NULL name ends the table.
        out.push_str(&format!(
            "static const llg_vpi_auto_t {name}[] = {{\n{rows}    {{ NULL, 0, 0u, 0u, 0u, 0u, 0, 0u }},\n}};\n"
        ));
    }
}

/// The index of the first automatic's address in the activation's address
/// array (`LLG_VPI_AUTOS_FIRST`); entry 0 holds the descriptor table.
pub(in crate::sim::emit_c) const VPI_AUTOS_FIRST: usize = 1;

/// Declare by-value native record formal `value` in a new shared frame (see
/// `Frame::shared_native_value`) and copy the caller's value and companion
/// containers, bound at `parameter`, into it.
fn shared_record_formal(
    frame: &mut Frame<'_, '_>,
    value: usize,
    formal: &IrFormal,
    parameter: &str,
) -> Result<(), String> {
    frame.shared_native_value(value)?;
    let target = frame.native_value_read(value)?;
    frame.line(format!("llg_native_value_copy({target}, {parameter});"));
    for (position, container) in formal.native_companions.iter().enumerate() {
        let storage = &frame.ctx.model.containers[*container];
        let (ty, _, _) = super::super::containers::activation_storage(storage, "")?;
        let copy = super::containers::copy_function(storage);
        let target = frame.container_name(*container)?;
        frame.line(format!(
            "{copy}(&{target}, ({ty}*){});",
            super::super::model::native_companion_param(parameter, position)
        ));
    }
    Ok(())
}

/// The address of formal `position` the activation's address array holds.
fn vpi_formal_address(frame: &Frame<'_, '_>, function: &IrFunc, position: usize) -> Option<String> {
    let formal = function.formals.get(position)?;
    if let Some(array) = formal.real_array {
        // The bound `double*` itself.
        return frame.fixed_arrays.get(&array).cloned();
    }
    if let Some(container) = formal.container {
        return frame
            .containers
            .get(&container)
            .map(|bound| format!("&{bound}"));
    }
    if let Some(shared) = formal
        .shared_local
        .as_ref()
        .filter(|_| formal.fixed_array.is_none())
    {
        return frame.vpi_binding_address(shared);
    }
    if formal.is_ref() {
        return Some(format!("r{position}"));
    }
    if formal.is_out {
        return Some(format!("o{position}"));
    }
    frame.vpi_binding_address(&format!("a{position}"))
}

/// The VPI automatics of `function` (37.39 detail 1): declares the
/// activation's address array, stores the addresses of the return variable,
/// `this` and the formals, and registers the body-scope locals, whose
/// declarations store theirs. Returns the descriptor table's name and the
/// array.
fn vpi_automatics(frame: &mut Frame<'_, '_>, function: &IrFunc) -> (String, String) {
    let table = vpi_automatic_table(&vpi_automatic_rows(function, frame.ctx.model));
    // Entry 0 receives the table at frame enter (LLG_VPI_AUTOS_TABLE).
    let slots = frame.declare_array(
        "void*",
        "vpi_autos",
        function.vpi_automatics.len() + VPI_AUTOS_FIRST,
    );
    let mut locals = HashMap::new();
    for (index, automatic) in function.vpi_automatics.iter().enumerate() {
        if vpi_auto_access(frame.ctx.model, function, automatic) == VpiAutoAccess::None {
            continue;
        }
        let address = match &automatic.storage {
            IrVpiAutoStorage::Return => frame.vpi_binding_address("_ret"),
            IrVpiAutoStorage::This => Some("&_this".to_owned()),
            IrVpiAutoStorage::Formal(position) => vpi_formal_address(frame, function, *position),
            IrVpiAutoStorage::Local(name) => {
                locals.insert(VpiAutoKey::Name(name.clone()), (index, automatic.block));
                continue;
            }
            IrVpiAutoStorage::Container(container) => {
                locals.insert(VpiAutoKey::Container(*container), (index, automatic.block));
                continue;
            }
            IrVpiAutoStorage::Array(array) => {
                locals.insert(VpiAutoKey::Array(*array), (index, automatic.block));
                continue;
            }
            IrVpiAutoStorage::NativeValue(value) => {
                locals.insert(VpiAutoKey::NativeValue(*value), (index, automatic.block));
                continue;
            }
            IrVpiAutoStorage::Unstored => None,
        };
        // An entry without an address stays NULL (the array starts zeroed).
        if let Some(address) = address {
            frame.line(format!(
                "{slots}[{}] = (void*)({address});",
                index + VPI_AUTOS_FIRST
            ));
        }
    }
    frame.vpi_autos = Some((slots.clone(), locals));
    (table, slots)
}

/// The source of `function`, its frame layout in coroutine form, its
/// resume points, and the caller temporaries a plain-form randomize feed
/// uses (0 otherwise).
fn render_function<'m>(
    ctx: &RCtx<'m>,
    function: &IrFunc,
    mut frame: Frame<'_, 'm>,
    coroutine: bool,
) -> Result<
    (
        String,
        Option<super::super::frame_layout::FrameLayout>,
        usize,
        usize,
    ),
    String,
> {
    // A recursive subprogram's coroutine returns its result through the
    // caller's `_llg_result` destination (see `recursive_function`).
    let synchronous = coroutine && frame.synchronous;
    frame.cell_eligibility = frame_cells::CellEligibility::analyze(ctx, &function.body);
    if function.dpi.is_some() {
        if coroutine {
            return dpi_context_shim(ctx, function, frame)
                .map(|(source, layout, sites)| (source, layout, sites, 0));
        }
        return Ok((
            super::super::model::owned_dpi_thunk(ctx.model, function)?,
            None,
            0,
            0,
        ));
    }
    // Non-coroutine packed results go to the caller's `_llg_result`.
    let packed_result = !coroutine && super::super::model::owned_packed_result(function);
    let return_type = if coroutine {
        "llg_co_status_t"
    } else if function.ret_string {
        "llg_string_t"
    } else if function.ret_chandle {
        "void*"
    } else {
        match function.ret {
            Some(IrType::Real { .. }) => "double",
            _ => "void",
        }
    };
    frame.cancellation_return = true;
    // Every call of a randomize feed passes the object it has checked
    // (`IrChandleExpr::Required` at the randomize call), so a feed checks
    // no receiver of its own.
    let checks_receiver = function.receiver_class.is_some() && function.rand_feed.is_none();
    if checks_receiver {
        frame.line(format!(
            "(void)llg_class_require(_this, {});",
            c_string_literal(&super::super::model::subroutine_null_site(
                function,
                "method call"
            ))
        ));
    }
    if function.ret_string || function.ret_chandle {
        let kind = if function.ret_string {
            NativeKind::String
        } else {
            NativeKind::Chandle
        };
        if function.automatic {
            frame.native_local("_ret", kind);
        } else {
            let index = ctx
                .model
                .funcs
                .iter()
                .position(|candidate| candidate.c_name == function.c_name)
                .ok_or_else(|| "native function is missing from model".to_owned())?;
            frame.native_bindings.insert_outermost(
                "_ret",
                NativeBinding {
                    address: format!("&_llg_native_ret_{index}"),
                    kind,
                    automatic: false,
                },
            );
        }
    }
    if let Some(ty) = function.ret {
        if function.automatic {
            let default = function.return_default.as_ref().map(|value| {
                IrExpr::new(
                    IrExprKind::Const(value.clone()),
                    value.width,
                    value.signed,
                    None,
                )
            });
            frame.local(
                "_ret",
                ty.width(),
                ty.signed(),
                ty.two_state(),
                default.as_ref(),
                None,
            )?;
            if let Some(binding) = frame.bindings.get_outermost_mut("_ret") {
                binding.shortreal = matches!(ty, IrType::Real { shortreal: true });
            }
        } else {
            let index = ctx
                .model
                .funcs
                .iter()
                .position(|candidate| candidate.c_name == function.c_name)
                .ok_or_else(|| "function is missing from its model".to_owned())?;
            let address = function.return_signal.map_or_else(
                || format!("&_llg_ret_{index}"),
                |signal| format!("&{}", ctx.model.signal(signal).c_name),
            );
            frame.bindings.insert_outermost(
                "_ret",
                Binding {
                    address,
                    width: ty.width(),
                    signed: ty.signed(),
                    two_state: ty.two_state(),
                    shortreal: matches!(ty, IrType::Real { shortreal: true }),
                    automatic: false,
                },
            );
        }
        frame.return_address = Some("&_ret".to_owned());
        frame.return_publishes = ctx.model.waveform && function.return_signal.is_some();
    }
    if let Some(caller) = &function.caller_frame {
        // A feed lowered in its caller's scope names the caller's formals and
        // borrowed storage as the caller's code does.
        frame.branch_formals = caller.formals().map(|index| ctx.model.func(index));
        frame.bind_caller_frame(caller)?;
    }
    for (index, formal) in function.formals.iter().enumerate() {
        if function.rand_feed.is_some() && index == crate::sim::ir::RAND_FEED_SITE {
            // A `uint32_t` read only by the problem's statements
            // (`Frame::rand_feed_index`).
            continue;
        }
        if function.rand_feed.is_some() && index == crate::sim::ir::RAND_FEED_STATUS {
            // The body writes the status as a local of the parameter's name.
            frame.bindings.insert_outermost(
                crate::sim::ir::RAND_FEED_STATUS_PARAM,
                Binding {
                    address: crate::sim::ir::RAND_FEED_STATUS_PARAM.to_owned(),
                    width: formal.width,
                    signed: formal.signed,
                    two_state: formal.two_state,
                    shortreal: false,
                    automatic: true,
                },
            );
            continue;
        }
        if let Some(container) = formal.container {
            let parameter = format!("{}{index}", if formal.is_address() { "o" } else { "a" });
            let storage = &ctx.model.containers[container];
            let (ty, _, _) = super::super::containers::activation_storage(storage, "")?;
            let bound = format!("(*({ty}*){parameter})");
            if storage.activation && formal.shared_local.is_some() {
                // Shared with fork branches: a copy in a function-scope
                // shared frame, copied back to an output at return.
                let owner = frame.scalar(
                    "llg_frame_t**",
                    "(llg_frame_t**)llg_value_scope_object(llg_value_scope_begin_object(sizeof(llg_frame_t*), llg_owned_frame_drop))"
                        .to_owned(),
                );
                frame.line(format!("*{owner} = llg_frame_new(3ULL);"));
                let target = frame.new_container_in(container, Some((&format!("*{owner}"), 0)))?;
                frame.line(format!(
                    "{}(&{target}, &{bound});",
                    super::containers::copy_function(storage)
                ));
                frame.containers.insert(container, target);
                frame.shared_cells.insert(
                    crate::sim::ir::shared_container_capture_name(container),
                    (format!("(*{owner})"), 0),
                );
            } else if storage.activation {
                frame.containers.insert(container, bound);
            } else if matches!(formal.mode, IrFormalMode::Input | IrFormalMode::Inout) {
                // Static subroutine storage keeps its own container; the
                // caller's fresh copy is consumed on entry.
                frame.line(format!(
                    "{}(&{}, &{bound});",
                    super::containers::copy_function(storage),
                    storage.c_name
                ));
            }
            continue;
        }
        if let Some(value) = formal.native_value {
            let parameter = format!("{}{index}", if formal.is_address() { "o" } else { "a" });
            if ctx.model.native_values[value].activation && formal.shared_local.is_some() {
                // Shared with fork branches: a copy in a function-scope
                // shared frame, copied back to an output at return.
                shared_record_formal(&mut frame, value, formal, &parameter)?;
                continue;
            }
            // Companion containers bind like container formals (SIM-007).
            for (position, container) in formal.native_companions.iter().enumerate() {
                let storage = &ctx.model.containers[*container];
                let (ty, _, _) = super::super::containers::activation_storage(storage, "")?;
                let bound = format!(
                    "(*({ty}*){})",
                    super::super::model::native_companion_param(&parameter, position)
                );
                if storage.activation {
                    frame.containers.insert(*container, bound);
                } else if matches!(formal.mode, IrFormalMode::Input | IrFormalMode::Inout) {
                    frame.line(format!(
                        "{}(&{}, &{bound});",
                        super::containers::copy_function(storage),
                        storage.c_name
                    ));
                }
            }
            if ctx.model.native_values[value].activation {
                frame.native_values.insert(value, parameter);
            } else if matches!(formal.mode, IrFormalMode::Input | IrFormalMode::Inout) {
                let address = frame.native_value_read(value)?;
                frame.line(format!("llg_native_value_copy({address}, {parameter});"));
            }
            continue;
        }
        if let Some(array) = formal.real_array {
            let parameter = format!(
                "{}{index}",
                if formal.is_ref() {
                    "r"
                } else if formal.is_out {
                    "o"
                } else {
                    "a"
                }
            );
            if formal.shared_local.is_some() && !formal.is_ref() {
                // Shared with detached fork branches: a copy in a frame of
                // its own, copied back to an output at return.
                frame.shared_fixed_array(array)?;
                let total = ctx.model.array(array).total;
                let target = frame.fixed_array_address(array)?;
                frame.line(format!(
                    "memcpy({target}, {parameter}, sizeof(double) * {total}ULL);"
                ));
            } else if formal.is_ref() || ctx.model.array(array).activation {
                frame.fixed_arrays.insert(array, parameter);
            } else if matches!(formal.mode, IrFormalMode::Input | IrFormalMode::Inout) {
                // Static subroutine storage keeps its own cells; the caller's
                // fresh copy is consumed on entry.
                let total = ctx.model.array(array).total;
                frame.line(format!(
                    "memcpy({}, {parameter}, sizeof(double) * {total}ULL);",
                    ctx.model.array(array).c_name
                ));
            }
            continue;
        }
        if let Some(array) = formal.fixed_array {
            let parameter = format!(
                "{}{index}",
                if formal.is_ref() {
                    "r"
                } else if formal.is_out {
                    "o"
                } else {
                    "a"
                }
            );
            if formal.shared_local.is_some() && !formal.is_ref() {
                // Shared with detached fork branches: a copy in a frame of
                // its own, copied back to an output at return.
                frame.shared_fixed_array(array)?;
                let address = frame.fixed_array_address(array)?;
                frame.line(format!(
                    "llg_fixed_array_copy({address}, {parameter}, {}, 0);",
                    u8::from(ctx.model.array(array).two_state)
                ));
            } else if formal.is_ref() || ctx.model.array(array).activation {
                frame.fixed_arrays.insert(array, parameter);
            } else if matches!(formal.mode, IrFormalMode::Input | IrFormalMode::Inout) {
                let address = frame.fixed_array_address(array)?;
                frame.line(format!(
                    "llg_fixed_array_copy({address}, {parameter}, {}, 0);",
                    u8::from(ctx.model.array(array).two_state)
                ));
            }
            continue;
        }

        if formal.event && formal.is_address() {
            // A `ref` event formal is the caller's handle; an inout works on
            // its own handle, assigned back at return. An output starts as a
            // new synchronization object, like an automatic event
            // declaration, and is never copied out (decision EVF-D1).
            let handle = if formal.is_ref() {
                format!("r{index}")
            } else {
                let initial = if formal.mode == IrFormalMode::Inout {
                    format!("o{index} ? o{index}->object : NULL")
                } else {
                    frame.line(format!("(void)o{index};"));
                    "llg_event_object_new()".to_owned()
                };
                let local =
                    frame.declare("llg_event_t", "event_formal", format!("{{ {initial} }}"));
                format!("&{local}")
            };
            frame
                .event_bindings
                .insert_outermost(&super::events::event_formal_binding(index), handle);
            continue;
        }
        if formal.is_address() {
            frame.line(format!(
                "(void){}{index};",
                if formal.is_ref() { "r" } else { "o" }
            ));
            continue;
        }
        let name = format!("a{index}");
        if formal.event {
            // A private handle copy: assigning the formal rebinds only this
            // activation, exactly like a by-value input.
            let handle = frame.declare("llg_event_t", "event_formal", name);
            frame.line(format!("(void){handle};"));
            frame.event_bindings.insert_outermost(
                &super::events::event_formal_binding(index),
                format!("&{handle}"),
            );
            continue;
        }
        if formal.string || formal.chandle {
            let kind = if formal.string {
                NativeKind::String
            } else {
                NativeKind::Chandle
            };
            let binding = frame.native_local(&name, kind);
            let initial = if formal.string {
                format!("llg_string_clone(&a{index})")
            } else {
                format!("a{index}")
            };
            frame.line(format!("*({}) = {initial};", binding.address));
            continue;
        }
        frame.local(
            &name,
            if formal.real { 0 } else { formal.width },
            formal.signed,
            formal.two_state,
            None,
            None,
        )?;
        if let Some(binding) = frame.bindings.get_outermost_mut(&name) {
            binding.shortreal = formal.shortreal;
        }
        let binding = frame
            .lookup(&name)
            .ok_or_else(|| "input owner was not created".to_owned())?;
        if formal.real {
            frame.line(format!(
                "*({}) = {};",
                binding.address,
                round_shortreal(name, formal.shortreal)
            ));
        } else {
            // Plain functions borrow packed inputs by address. The caller
            // converted the actual to the formal's type.
            let source = if coroutine {
                format!("&{name}")
            } else {
                name.clone()
            };
            frame.line(if frame.word_cell(&binding.address, binding.width) {
                let shape = format!("{}, {}", binding.width, u8::from(binding.signed));
                format!(
                    "llg_nv_store_words({0}, LLG_NV_A({source}, {shape}), LLG_NV_B({source}, {shape}), {shape});",
                    binding.address
                )
            } else {
                format!("sv4_copy({}, {source});", binding.address)
            });
        }
    }
    // Shared output cells are owned by the function scope, so they outlive
    // the body's scopes until the copy-back below.
    let mut shared_outputs = HashMap::new();
    for (index, formal) in function.formals.iter().enumerate() {
        if let Some(local) = formal.shared_local.as_ref().filter(|_| formal.string) {
            frame.statement(&IrStmt::SharedString {
                name: local.clone(),
                init: Some(IrStringExpr::FormalRead(index)),
                observed: formal.shared_observed,
            })?;
            continue;
        }
        if let Some(local) = formal.shared_local.as_ref().filter(|_| formal.chandle) {
            frame.statement(&IrStmt::Object(Box::new(
                crate::sim::ir::IrObjectStmt::ChandleDeclareShared(
                    local.clone(),
                    Some(IrChandleExpr::FormalRead(index)),
                ),
            )))?;
            continue;
        }
        if let Some(local) = formal.shared_local.as_ref().filter(|_| {
            formal.container.is_none()
                && formal.native_value.is_none()
                && formal.real_array.is_none()
                && formal.fixed_array.is_none()
        }) {
            let width = if formal.real { 0 } else { formal.width };
            let initial = IrExpr::new(IrExprKind::FormalRead(index), width, formal.signed, None);
            frame.shared_local(
                local,
                width,
                formal.signed,
                formal.two_state,
                Some(&initial),
            )?;
            let address = frame
                .lookup(local)
                .ok_or("shared output formal has no cell")?
                .address;
            shared_outputs.insert(index, address);
        }
    }
    // VPI frames (37.39): a catalog model brackets the body once the inputs
    // are in place; the runtime flag keeps a model without an application
    // at one load and branch per call.
    let vpi_name = vpi_frame_name(ctx, function);
    let autos_table = vpi_name
        .as_ref()
        .filter(|_| has_vpi_automatics(ctx.model, function))
        .map(|_| vpi_automatics(&mut frame, function));
    let vpi_frame = vpi_name.map(|name| {
        let enter = match &autos_table {
            Some((table, slots)) => format!(
                "llg_vpi_frame_enter_autos({}, {table}, {slots})",
                c_string_literal(&name)
            ),
            None => format!("llg_vpi_frame_enter({})", c_string_literal(&name)),
        };
        frame.scalar("uint64_t", format!("llg_vpi_frames_on ? {enter} : 0u"))
    });
    if checks_receiver {
        // A method entered with a null receiver (reported above) returns at
        // once, like a `return`, rather than run on a null object.
        frame.line("if (!_this) goto _llg_return;");
    }
    // The frame also ends where control leaves the scope of its body
    // locals, before that scope releases them (`Frame::vpi_frame_end`).
    frame.vpi_frame_serial = vpi_frame.clone();
    frame.block(&function.body)?;
    // A plain-form randomize feed without registered frame cells marks no
    // frame, as the inline feed it replaces marked none: its body block ends
    // its scopes, and on a run exit the caller's marks end what is left, as
    // they end the caller's own. Registered frame cells live on this C stack,
    // so with any of them the feed ends its scopes itself; a cell that owns
    // nothing (`Frame::cell_owns_nothing`) registers no node.
    let feed_mark = coroutine || function.rand_feed.is_none() || frame.has_stack_cell_owners();
    frame.vpi_frame_serial = None;
    frame.line("goto _llg_return;");
    frame.line("_llg_return: ;");
    if let Some(serial) = vpi_frame {
        frame.line(format!("if ({serial}) llg_vpi_frame_exit({serial});"));
    }
    for (index, formal) in function.formals.iter().enumerate() {
        let shared_out = formal.shared_local.is_some() && formal.is_out && !formal.is_ref();
        if let Some(array) = formal.real_array.filter(|_| shared_out) {
            let total = ctx.model.array(array).total;
            let source = frame.fixed_array_address(array)?;
            frame.line(format!(
                "memcpy(o{index}, {source}, sizeof(double) * {total}ULL);"
            ));
        }
        if let Some(array) = formal.fixed_array.filter(|_| shared_out) {
            let source = frame.fixed_array_address(array)?;
            frame.line(format!(
                "llg_fixed_array_copy(o{index}, {source}, {}, 0);",
                u8::from(ctx.model.array(array).two_state)
            ));
        }
        if let Some(container) = formal
            .container
            .filter(|_| formal.shared_local.is_some() && formal.is_out)
        {
            let storage = &ctx.model.containers[container];
            let (ty, _, _) = super::super::containers::activation_storage(storage, "")?;
            let target = frame.container_name(container)?;
            frame.line(format!(
                "{}(({ty}*)o{index}, &{target});",
                super::containers::copy_function(storage)
            ));
        }
        if let Some(value) = formal
            .native_value
            .filter(|_| formal.shared_local.is_some() && formal.is_out)
        {
            let parameter = format!("o{index}");
            let source = frame.native_value_read(value)?;
            frame.line(format!("llg_native_value_copy({parameter}, {source});"));
            for (position, container) in formal.native_companions.iter().enumerate() {
                let storage = &ctx.model.containers[*container];
                let (ty, _, _) = super::super::containers::activation_storage(storage, "")?;
                let source = frame.container_name(*container)?;
                frame.line(format!(
                    "{}(({ty}*){}, &{source});",
                    super::containers::copy_function(storage),
                    super::super::model::native_companion_param(&parameter, position)
                ));
            }
        }
        if let Some(local) = formal.shared_local.as_ref().filter(|_| formal.chandle) {
            let value = frame.chandle(&IrChandleExpr::LocalRead(local.clone()))?;
            frame.line(format!("*o{index} = {value};"));
        }
        if let Some(local) = formal.shared_local.as_ref().filter(|_| formal.string) {
            frame.string_assign(
                &format!("o{index}"),
                &IrStringExpr::LocalRead(local.clone()),
            )?;
        }
        if let Some(cell) = shared_outputs.get(&index) {
            frame.line(if formal.real {
                format!("*o{index} = *{cell};")
            } else {
                format!("sv4_copy(o{index}, {cell});")
            });
        }
        if formal.event && formal.mode == IrFormalMode::Inout {
            let handle = frame
                .event_bindings
                .get_outermost(&super::events::event_formal_binding(index))
                .cloned()
                .ok_or("event output formal has no handle")?;
            frame.line(format!(
                "if (o{index}) llg_event_assign(o{index}, {handle});"
            ));
        }
        if let Some(container) = formal
            .container
            .filter(|container| !ctx.model.containers[*container].activation && formal.is_out)
        {
            let storage = &ctx.model.containers[container];
            let (ty, _, _) = super::super::containers::activation_storage(storage, "")?;
            frame.line(format!(
                "{}(({ty}*)o{index}, &{});",
                super::containers::copy_function(storage),
                storage.c_name
            ));
        }
        if let Some(value) = formal
            .native_value
            .filter(|value| !ctx.model.native_values[*value].activation && formal.is_out)
        {
            let address = frame.native_value_read(value)?;
            frame.line(format!("llg_native_value_copy(o{index}, {address});"));
            for (position, container) in formal.native_companions.iter().enumerate() {
                let storage = &ctx.model.containers[*container];
                let (ty, _, _) = super::super::containers::activation_storage(storage, "")?;
                frame.line(format!(
                    "{}(({ty}*){}, &{});",
                    super::containers::copy_function(storage),
                    super::super::model::native_companion_param(&format!("o{index}"), position),
                    storage.c_name
                ));
            }
        }
        if let Some(array) = formal
            .real_array
            .filter(|array| !ctx.model.array(*array).activation && formal.is_out)
        {
            let total = ctx.model.array(array).total;
            frame.line(format!(
                "memcpy(o{index}, {}, sizeof(double) * {total}ULL);",
                ctx.model.array(array).c_name
            ));
        }
        if let Some(array) = formal
            .fixed_array
            .filter(|array| !ctx.model.array(*array).activation && formal.is_out)
        {
            let address = frame.fixed_array_address(array)?;
            frame.line(format!(
                "llg_fixed_array_copy(o{index}, {address}, {}, 0);",
                u8::from(ctx.model.array(array).two_state)
            ));
        }
    }

    if coroutine {
        if synchronous {
            if function.ret_string || function.ret_chandle {
                let kind = if function.ret_string {
                    NativeKind::String
                } else {
                    NativeKind::Chandle
                };
                let binding = frame.native_lookup("_ret", kind)?;
                frame.line(if function.ret_string {
                    format!("*(_llg_result) = llg_string_clone({});", binding.address)
                } else {
                    format!("*(_llg_result) = *({});", binding.address)
                });
            } else if let Some(ty) = function.ret {
                let binding = frame
                    .lookup("_ret")
                    .ok_or_else(|| "return owner was not created".to_owned())?;
                if ty.width() == 0 {
                    frame.line(format!(
                        "*(_llg_result) = {};",
                        round_shortreal(
                            format!("*({})", binding.address),
                            matches!(ty, IrType::Real { shortreal: true })
                        )
                    ));
                } else {
                    // As for a plain return: copy, a queued NBA may retain the cell.
                    let source = frame.local_read_address(&binding.address, ty.width());
                    frame.line(format!("sv4_copy(_llg_result, {source});"));
                }
            }
        }
        frame.end_frame_scopes();
        frame.poison_completed_frame();
        frame.line("return LLG_CO_DONE;");
    } else if function.ret_string || function.ret_chandle {
        let kind = if function.ret_string {
            NativeKind::String
        } else {
            NativeKind::Chandle
        };
        let binding = frame.native_lookup("_ret", kind)?;
        let value = if function.ret_string {
            format!("llg_string_clone({})", binding.address)
        } else {
            format!("*({})", binding.address)
        };
        frame.line(format!("{return_type} _llg_returned = {value};"));
        frame.end_frame_scopes();
        frame.line("return _llg_returned;");
    } else if let Some(ty) = function.ret {
        let binding = frame
            .lookup("_ret")
            .ok_or_else(|| "return owner was not created".to_owned())?;
        if ty.width() == 0 {
            frame.line(format!(
                "double _llg_returned = {};",
                round_shortreal(
                    format!("*({})", binding.address),
                    matches!(ty, IrType::Real { shortreal: true })
                )
            ));
            frame.end_frame_scopes();
            frame.line("return _llg_returned;");
        } else {
            // A queued selected NBA may still retain this return cell. Copy
            // instead of moving its payload before that NBA commits.
            let source = frame.local_read_address(&binding.address, ty.width());
            frame.line(format!("sv4_copy(_llg_result, {source});"));
            frame.end_frame_scopes();
            frame.line("return;");
        }
    } else {
        if feed_mark {
            frame.end_frame_scopes();
        }
        frame.line("return;");
    }
    let guard = if synchronous && super::super::model::owned_packed_result(function) {
        format!(
            "{} return LLG_CO_DONE;",
            super::super::destinations::assign("F->_llg_result", &function.ret_x())
        )
    } else if synchronous && !function.ret_string && !function.ret_chandle && function.ret.is_some()
    {
        format!(
            "*F->_llg_result = {}; return LLG_CO_DONE;",
            function.ret_x()
        )
    } else if coroutine {
        "return LLG_CO_DONE;".to_owned()
    } else if function.ret_string {
        "return (llg_string_t){0};".to_owned()
    } else if function.ret_chandle {
        "return NULL;".to_owned()
    } else if packed_result {
        format!(
            "{} return;",
            super::super::destinations::assign("_llg_result", &function.ret_x())
        )
    } else if function.ret.is_some() {
        format!("return {};", function.ret_x())
    } else {
        "return;".to_owned()
    };
    let signature = if coroutine {
        "llg_co_frame_t* co, llg_co_chain_t* ch".to_owned()
    } else {
        super::super::model::owned_func_params(function)
    };
    let helpers = frame.outlined_helpers();
    let feed_temps = (!coroutine && function.rand_feed.is_some()).then(|| frame.temp_slots());
    let prologue = if feed_temps.is_some() {
        frame.feed_prologue(feed_mark)?
    } else {
        frame.prologue()
    };
    let dispatch = frame.dispatch();
    let macro_epilogue = frame.macro_epilogue();
    let sites = frame.recursive_sites();
    let (body, layout, cached_locals) = if coroutine {
        let finished = frame.into_coframe()?;
        (finished.body, Some(finished.layout), finished.cached_locals)
    } else {
        (frame.body().into_owned(), None, String::new())
    };
    let depth = if coroutine { "F->depth" } else { "depth" };
    let name = if synchronous {
        format!("{}_co", function.c_name)
    } else {
        function.c_name.clone()
    };
    let coroutine_prologue = if coroutine {
        format!("    {name}_frame_t* F = ({name}_frame_t*)co;\n{cached_locals}{dispatch}")
    } else {
        String::new()
    };
    let source = format!("{helpers}static {return_type} {name}({signature}) {{\n{coroutine_prologue}    if ({depth} >= 256) {{ llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, \"recursion limit exceeded\"); {guard} }}\n{prologue}{body}\n}}\n{macro_epilogue}");
    Ok((source, layout, sites, feed_temps.unwrap_or(0)))
}

/// The coroutine of a suspendable context import (ADV-018): its one resume
/// point is the arena call of an exported task the foreign code requests.
fn dpi_context_shim(
    ctx: &RCtx<'_>,
    function: &IrFunc,
    mut frame: Frame<'_, '_>,
) -> Result<
    (
        String,
        Option<super::super::frame_layout::FrameLayout>,
        usize,
    ),
    String,
> {
    if frame.synchronous {
        return Err(format!(
            "DPI-C import `{}` cannot be a recursive coroutine",
            function.c_name
        ));
    }
    let index = ctx
        .model
        .funcs
        .iter()
        .position(|candidate| candidate.c_name == function.c_name)
        .ok_or_else(|| "DPI-C import is missing from its model".to_owned())?;
    let slot = frame.take_call_slot(index, "llg_co_anchor_t")?;
    if slot.mechanism != crate::sim::execution::CallMechanism::Arena {
        return Err(format!(
            "DPI-C import `{}` call site {} is not an arena call",
            function.c_name, slot.resume
        ));
    }
    frame.frame_field("llg_dpi_context_t*", "_dpi_ctx")?;
    frame.frame_field("llg_co_anchor_t*", "_dpi_slot")?;
    let dispatch = frame.dispatch();
    let finished = frame.into_coframe()?;
    let source =
        super::super::model::owned_dpi_context_shim(ctx.model, function, slot.resume, &dispatch)?;
    Ok((source, Some(finished.layout), 0))
}

// The renderer inputs of every other body plus the outlining decision and
// the process's clock domain membership; bundling them would only rename the
// same tuple.
#[allow(clippy::too_many_arguments)]
pub(in crate::sim::emit_c) fn coroutine_process<'a, 'm>(
    ctx: &'a RCtx<'m>,
    process: &IrProcess,
    process_index: usize,
    execution: &ExecutionProcess,
    analysis: &ExecutionAnalysis,
    frame_upper_bounds: &BTreeMap<usize, usize>,
    names: &'a StorageNames<'m>,
    outline: bool,
    domain_member: bool,
    skip_reads: Option<&[IrDependency]>,
    active_locals: bool,
) -> Result<CoroutineProcessBody, String> {
    coroutine_process_unlocated(
        ctx,
        process,
        process_index,
        execution,
        analysis,
        frame_upper_bounds,
        names,
        outline,
        domain_member,
        skip_reads,
        active_locals,
    )
    .map_err(|error| locate_at_origin(process.origin(), error))
}

#[allow(clippy::too_many_arguments)]
fn coroutine_process_unlocated<'a, 'm>(
    ctx: &'a RCtx<'m>,
    process: &IrProcess,
    process_index: usize,
    execution: &ExecutionProcess,
    analysis: &ExecutionAnalysis,
    frame_upper_bounds: &BTreeMap<usize, usize>,
    names: &'a StorageNames<'m>,
    outline: bool,
    domain_member: bool,
    skip_reads: Option<&[IrDependency]>,
    active_locals: bool,
) -> Result<CoroutineProcessBody, String> {
    let mut frame = Frame::new_coframe(
        ctx,
        analysis,
        CoroutineId::Process(process_index),
        frame_upper_bounds,
    )?;
    frame.storage_names = Some(names);
    if outline {
        frame.enable_outlining(&process.c_name, false);
    }
    frame.batch_owner = Some(process.c_name.clone());
    frame.instance_payloads =
        super::super::model::sharing::generate_iteration(process.label()) || process.port_link();
    frame.domain_member = domain_member;
    frame.domain_skip_reads = skip_reads.map(<[IrDependency]>::to_vec);
    frame.active_locals = active_locals;
    let (source, layout, net_batches) = render_process(ctx, process, execution, frame, true)?;
    Ok((
        source,
        layout.ok_or_else(|| "coroutine process has no frame layout".to_owned())?,
        net_batches,
    ))
}

pub(in crate::sim::emit_c) fn process<'a, 'm>(
    ctx: &'a RCtx<'m>,
    process: &IrProcess,
    execution: &ExecutionProcess,
    names: &'a StorageNames<'m>,
) -> Result<String, String> {
    let mut frame = Frame::new(ctx);
    frame.storage_names = Some(names);
    // A final procedure is never shared between instances.
    frame.enable_outlining(&process.c_name, false);
    render_process(ctx, process, execution, frame, false)
        .map(|(source, _, _)| source)
        .map_err(|error| locate_at_origin(process.origin(), error))
}

/// The placeholder of a member's description, which names its outputs and
/// temporaries once its body is rendered.
const MEMBER_DESCRIPTION: &str = "__llg_member_description__";

/// The plain function of combinational member `process`
/// (`llg_comb_fn_t`, scheduler/combinational.c): one evaluation of it, or,
/// with `describe` set, its description (and an `always @*` member's start).
/// Its temporaries are the runtime's `_llg_t`; a body shared between
/// instances reads its instance record through `context`. The root of a
/// group (`execution::MemberFusion`) evaluates `fused` once the runtime has
/// fused its group (`llg_comb_fused`), and `evaluation.body`, which reads the
/// absorbed members' outputs, before. `active_locals`: `Frame::active_locals`.
pub(in crate::sim::emit_c) fn member_function<'a, 'm>(
    ctx: &'a RCtx<'m>,
    process: &IrProcess,
    evaluation: &crate::sim::execution::MemberEvaluation<'_>,
    fused: Option<&[IrStmt]>,
    names: &'a StorageNames<'m>,
    active_locals: bool,
) -> Result<(String, super::net_batches::ProcessTables), String> {
    member_function_unlocated(ctx, process, evaluation, fused, names, active_locals)
        .map_err(|error| locate_at_origin(process.origin(), error))
}

fn member_function_unlocated<'a, 'm>(
    ctx: &'a RCtx<'m>,
    process: &IrProcess,
    evaluation: &crate::sim::execution::MemberEvaluation<'_>,
    fused: Option<&[IrStmt]>,
    names: &'a StorageNames<'m>,
    active_locals: bool,
) -> Result<(String, super::net_batches::ProcessTables), String> {
    let mut frame = Frame::new(ctx);
    frame.storage_names = Some(names);
    frame.active_locals = active_locals;
    frame.instance_payloads =
        super::super::model::sharing::generate_iteration(process.label()) || process.port_link();
    frame.comb_outputs = Some(Default::default());
    // A member's contributions to consecutive driver slots loop over one
    // row table like a process's (`net_batches.rs`).
    frame.batch_owner = Some(process.c_name.clone());
    frame.cell_eligibility = frame_cells::CellEligibility::analyze(
        ctx,
        evaluation
            .leading
            .iter()
            .chain(evaluation.body)
            .chain(fused.into_iter().flatten()),
    );
    frame
        .cell_eligibility
        .exclude_dependencies(evaluation.reads);
    let dependencies = evaluation
        .reads
        .iter()
        .map(|dependency| frame.dependency(dependency))
        .collect::<Result<Vec<_>, _>>()?;
    frame.line("(void)context;");
    frame.line("(void)_llg_t;");
    frame.line("if (LLG_CO_UNLIKELY(describe != NULL)) {");
    frame.line(MEMBER_DESCRIPTION);
    frame.block(evaluation.leading)?;
    frame.line("goto _llg_return;");
    frame.line("}");
    if let Some(fused) = fused {
        frame.line("if (LLG_CO_LIKELY(llg_comb_fused)) {");
        frame.block(fused)?;
        frame.line("} else {");
        frame.block(evaluation.body)?;
        frame.line("}");
    } else {
        frame.block(evaluation.body)?;
    }
    frame.block(evaluation.leading)?;
    frame.line("goto _llg_return;");
    frame.line("_llg_return: ;");
    frame.end_frame_scopes();
    frame.line("return;");
    let helpers = frame.outlined_helpers();
    if !helpers.is_empty() {
        return Err("a combinational member body was outlined".to_owned());
    }
    // The temporaries are the runtime's: the member marks its frame only
    // when its body registers an owner.
    let prologue = frame.feed_prologue(frame.registers_owners())?;
    let outputs = frame.comb_outputs.take().unwrap_or_default();
    let (entries, counts) = outputs.describe_entries();
    let description = format!(
        "if (llg_comb_describe{}(describe, {}, {}, {}, {}{}u, {}u, {})) goto _llg_return;",
        if counts.is_some() { "_runs" } else { "" },
        // A member whose evaluation reads nothing that changes waits on nothing.
        if dependencies.is_empty() {
            "NULL".to_owned()
        } else {
            format!(
                "(const llg_wait_dependency_t[]){{ {} }}",
                dependencies.join(", ")
            )
        },
        dependencies.len(),
        if entries.is_empty() {
            "NULL".to_owned()
        } else {
            format!("(sv4_t* const[]){{ {} }}", entries.join(", "))
        },
        counts.map_or_else(String::new, |counts| {
            format!(
                "(const uint32_t[]){{ {} }}, ",
                counts
                    .iter()
                    .map(|count| format!("{count}u"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }),
        entries.len(),
        frame.temp_slots(),
        if evaluation.waits_first {
            "LLG_COMB_WAITS_FIRST"
        } else {
            "0u"
        },
    );
    let body = frame.body().replacen(MEMBER_DESCRIPTION, &description, 1);
    let source = format!(
        "static void {}(void* context, sv4_t* _llg_t, llg_comb_describe_t* describe) {{\n{prologue}{body}\n}}\n{}",
        process.c_name,
        frame.macro_epilogue()
    );
    Ok((source, std::mem::take(&mut frame.net_batches)))
}

fn render_process(
    ctx: &RCtx<'_>,
    process: &IrProcess,
    execution: &ExecutionProcess,
    mut frame: Frame<'_, '_>,
    coroutine: bool,
) -> Result<ProcessBody, String> {
    frame.cell_eligibility = frame_cells::CellEligibility::analyze(
        ctx,
        execution.blocks.iter().flat_map(|block| &block.operations),
    );
    for block in &execution.blocks {
        if let ExecutionTerminator::Suspend {
            trigger: TriggerPlan::Signals(reads),
            ..
        } = &block.terminator
        {
            frame.cell_eligibility.exclude_dependencies(reads);
        }
    }
    let label = |block| format!("_llg_exec_{}_b{block}", execution.semantic_process);
    frame.line(format!("goto {};", label(execution.entry)));
    for (index, block) in execution.blocks.iter().enumerate() {
        frame.line(format!("{}: ;", label(index)));
        frame.begin_block(&block.operations);
        frame.statements(&block.operations)?;
        if let ExecutionTerminator::Suspend {
            trigger: TriggerPlan::Signals(reads),
            region,
            ..
        } = &block.terminator
        {
            frame.wait_any(
                reads,
                Some(*region),
                crate::sim::execution::SuspensionOperation::ProcessTrigger,
            )?;
        }
        frame.end_block();
        match &block.terminator {
            ExecutionTerminator::Complete => frame.line("goto _llg_return;"),
            ExecutionTerminator::Jump { target }
            | ExecutionTerminator::Suspend { resume: target, .. } => {
                if *target <= index {
                    frame.line(format!(
                        "if ({}) {}",
                        crate::sim::emit_c::budget_check(&c_string_literal(process.label())),
                        if coroutine {
                            "return LLG_CO_EXIT;"
                        } else {
                            "goto _llg_return;"
                        }
                    ));
                }
                if frame.domain_member && *target <= index {
                    // A clock domain member's turn ends here: the domain
                    // resumes it at its event control for the next one, so
                    // the statement counters in front of the control count
                    // this iteration's pass now.
                    let resume = frame.domain_resume.ok_or_else(|| {
                        "internal error: a clock domain member's loop has no event control"
                            .to_owned()
                    })?;
                    let head = &execution.blocks[*target].operations;
                    let counters = head
                        .iter()
                        .take_while(|operation| operation.is_statement_hit())
                        .count();
                    if !head.get(counters).is_some_and(|control| {
                        matches!(control.unlocated(), IrStmt::WaitEvents { .. })
                    }) {
                        return Err(
                            "internal error: a clock domain member's loop returns past its event control"
                                .to_owned(),
                        );
                    }
                    frame.statements(&head[..counters])?;
                    frame.line(format!("LLG_CO_SUSPEND_AT(co, {resume});"));
                } else {
                    frame.line(format!("goto {};", label(*target)));
                }
            }
        }
    }
    frame.line("goto _llg_return;");
    frame.line("_llg_return: ;");
    frame.end_frame_scopes();
    if coroutine {
        frame.poison_completed_frame();
        frame.line("return LLG_CO_DONE;");
        frame.domain_skip_tail();
    } else {
        frame.line("return;");
    }
    let helpers = frame.outlined_helpers();
    let prologue = frame.prologue();
    let dispatch = frame.dispatch();
    let macro_epilogue = frame.macro_epilogue();
    let net_batches = std::mem::take(&mut frame.net_batches);
    let (body, layout, cached_locals) = if coroutine {
        let finished = frame.into_coframe()?;
        (finished.body, Some(finished.layout), finished.cached_locals)
    } else {
        (frame.body().into_owned(), None, String::new())
    };
    let frame_pointer = if coroutine {
        format!(
            "    {}_frame_t* F = ({}_frame_t*)co;\n{cached_locals}{dispatch}",
            process.c_name, process.c_name
        )
    } else {
        String::new()
    };
    let source = format!(
        "{helpers}static {} {}({}) {{\n{frame_pointer}{prologue}{body}\n}}\n{macro_epilogue}",
        if coroutine { "llg_co_status_t" } else { "void" },
        process.c_name,
        if coroutine {
            "llg_co_frame_t* co, llg_co_chain_t* ch"
        } else {
            "void"
        },
    );
    Ok((source, layout, net_batches))
}

/// A helper of a process or of `function` (`None` for a process): fork
/// branches of a subroutine may name its `ref` formals.
pub(in crate::sim::emit_c) fn pre_function<'a, 'm>(
    ctx: &'a RCtx<'m>,
    pre: &IrPreFn,
    function: Option<&'m IrFunc>,
    names: &'a StorageNames<'m>,
) -> Result<String, String> {
    callbacks::render(ctx, pre, function, names).map_err(|error| match pre.origin() {
        Some(origin) => locate_at_origin(origin, error),
        None => error,
    })
}

#[allow(clippy::too_many_arguments)]
pub(in crate::sim::emit_c) fn coroutine_branch<'a, 'm>(
    ctx: &'a RCtx<'m>,
    pre: &IrPreFn,
    function: Option<&'m IrFunc>,
    owner: CoroutineId,
    analysis: &ExecutionAnalysis,
    frame_upper_bounds: &BTreeMap<usize, usize>,
    names: &'a StorageNames<'m>,
    outline: bool,
) -> Result<(String, super::super::frame_layout::FrameLayout), String> {
    callbacks::coroutine_branch(
        ctx,
        pre,
        function,
        owner,
        analysis,
        frame_upper_bounds,
        names,
        outline,
    )
}
