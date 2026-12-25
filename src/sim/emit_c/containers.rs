//! C storage of dynamically sized unpacked containers: declarations,
//! value descriptors, activation storage and destruction.

use crate::sim::ir::{IrAssocKey, IrContainerElement, IrContainerKind, CLASS_KEY_WIDTH};

/// Runtime nominal identity of a frontend type id; zero is reserved.
fn nominal_type_id(type_id: u64, label: &str) -> Result<u64, String> {
    type_id
        .checked_add(1)
        .ok_or_else(|| format!("value descriptor type identity of {label} is not representable"))
}

#[derive(Clone)]
struct ValueDescriptorNode {
    element: IrContainerElement,
    child: Option<usize>,
    members: Vec<usize>,
}

fn collect_value_descriptor(
    element: &IrContainerElement,
    nodes: &mut Vec<ValueDescriptorNode>,
) -> usize {
    let index = nodes.len();
    nodes.push(ValueDescriptorNode {
        element: element.clone(),
        child: None,
        members: Vec::new(),
    });
    match element {
        IrContainerElement::FixedArray { element, .. }
        | IrContainerElement::Container { element, .. } => {
            nodes[index].child = Some(collect_value_descriptor(element, nodes));
        }
        IrContainerElement::Aggregate { members, .. } => {
            let member_indices = members
                .iter()
                .map(|member| collect_value_descriptor(&member.element, nodes))
                .collect();
            nodes[index].members = member_indices;
        }
        _ => {}
    }
    index
}

fn value_descriptor(container: &crate::sim::ir::IrContainer) -> Result<(String, String), String> {
    value_descriptor_tables(
        &container.element,
        &format!("{}_llg_value", container.c_name),
        &container.c_name,
    )
}

/// Static `llg_value_desc_t` tables for one recursive value type, named from
/// `prefix`; returns the declarations and the root descriptor name. Nominal
/// identities are offset by one because the runtime reserves zero.
pub(super) fn value_descriptor_tables(
    element: &IrContainerElement,
    prefix: &str,
    label: &str,
) -> Result<(String, String), String> {
    let mut nodes = Vec::new();
    let root = collect_value_descriptor(element, &mut nodes);
    let container_name = label;
    let names = (0..nodes.len())
        .map(|index| format!("{prefix}_desc_{index}"))
        .collect::<Vec<_>>();
    let member_names = (0..nodes.len())
        .map(|index| format!("{prefix}_members_{index}"))
        .collect::<Vec<_>>();
    let mut out = String::new();
    for name in &names {
        out.push_str(&format!("static const llg_value_desc_t {name};\n"));
    }
    for (index, node) in nodes.iter().enumerate() {
        if !node.members.is_empty() {
            let entries = node
                .members
                .iter()
                .map(|member| format!("{{ &{} }}", names[*member]))
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!(
                "static const llg_value_member_desc_t {}[] = {{ {} }};\n",
                member_names[index], entries
            ));
        }
    }
    for (index, node) in nodes.iter().enumerate() {
        let (kind, type_id, width, signed, two_state, real_short, count) = match &node.element {
            IrContainerElement::Packed {
                width,
                signed,
                two_state,
            } => (
                "LLG_VALUE_PACKED",
                0,
                *width,
                *signed as u8,
                *two_state as u8,
                0,
                0,
            ),
            IrContainerElement::Real { shortreal } => {
                ("LLG_VALUE_REAL", 0, 0, 0, 0, *shortreal as u8, 0)
            }
            IrContainerElement::String => ("LLG_VALUE_STRING", 0, 0, 0, 0, 0, 0),
            IrContainerElement::Chandle => ("LLG_VALUE_CHANDLE", 0, 0, 0, 0, 0, 0),
            IrContainerElement::Event => ("LLG_VALUE_EVENT", 0, 0, 0, 0, 0, 0),
            IrContainerElement::Union { .. } => {
                return Err(
                    "unpacked unions in resizable containers require overlay storage".into(),
                );
            }
            IrContainerElement::Aggregate { type_id, members } => (
                "LLG_VALUE_AGGREGATE",
                nominal_type_id(*type_id, container_name)?,
                0,
                0,
                0,
                0,
                members.len(),
            ),
            IrContainerElement::FixedArray { dimensions, .. } => {
                let count = dimensions
                    .iter()
                    .try_fold(1u128, |total, (left, right)| {
                        let extent = (i64::from(*left) - i64::from(*right))
                            .unsigned_abs()
                            .checked_add(1)?;
                        total.checked_mul(u128::from(extent))
                    })
                    .ok_or_else(|| {
                        format!(
                            "container {} fixed element count overflows C size_t",
                            container_name
                        )
                    })?;
                let count = usize::try_from(count).map_err(|_| {
                    format!(
                        "container {} fixed element count is not host-representable",
                        container_name
                    )
                })?;
                let kind = if crate::sim::ir::fixed_cells(&node.element) {
                    "LLG_VALUE_FIXED_CELLS"
                } else {
                    "LLG_VALUE_FIXED_ARRAY"
                };
                (kind, 0, 0, 0, 0, 0, count)
            }
            IrContainerElement::Container {
                type_id,
                key: Some(key),
                ..
            } => {
                // The descriptor's packed fields give the integral key;
                // `item_count` names the other kinds of key.
                let (width, signed, two_state, kind) = match key {
                    IrAssocKey::Wildcard => (0, false, false, 0),
                    IrAssocKey::Integral {
                        width,
                        signed,
                        two_state,
                    } => (*width, *signed, *two_state, 0),
                    IrAssocKey::String => (0, false, false, 1),
                    IrAssocKey::Handle { object: true } => (0, false, false, 2),
                    IrAssocKey::Handle { object: false } => (CLASS_KEY_WIDTH, false, true, 0),
                };
                (
                    "LLG_VALUE_ASSOC",
                    nominal_type_id(*type_id, container_name)?,
                    width,
                    u8::from(signed),
                    u8::from(two_state),
                    0,
                    kind,
                )
            }
            IrContainerElement::Container {
                type_id,
                kind,
                maximum_elements,
                ..
            } => {
                // `item_count` tells a dynamic array (0) from a queue (1)
                // and carries a queue's bound above that.
                let count = if **kind == *crate::sim::ir::NESTED_QUEUE_KIND {
                    maximum_elements
                        .map_or(Some(1), |bound| {
                            usize::try_from(bound.get()).ok()?.checked_add(1)
                        })
                        .ok_or_else(|| {
                            format!(
                                "container {container_name} nested queue bound is not host-representable"
                            )
                        })?
                } else {
                    0
                };
                (
                    "LLG_VALUE_CONTAINER",
                    nominal_type_id(*type_id, container_name)?,
                    0,
                    0,
                    0,
                    0,
                    count,
                )
            }
            IrContainerElement::Opaque { type_id, kind } => (
                if kind == crate::sim::ir::PROCESS_ELEMENT_KIND {
                    "LLG_VALUE_PROCESS"
                } else {
                    "LLG_VALUE_OPAQUE"
                },
                nominal_type_id(*type_id, container_name)?,
                0,
                0,
                0,
                0,
                0,
            ),
        };
        let child = node
            .child
            .map(|child| format!("&{}", names[child]))
            .unwrap_or_else(|| "NULL".to_owned());
        let members = if node.members.is_empty() {
            "NULL".to_owned()
        } else {
            member_names[index].clone()
        };
        out.push_str(&format!(
            "static const llg_value_desc_t {} = {{ {}, UINT64_C({}), {}, {}, {}, {}, {}, {}, {}, {} }};\n",
            names[index],
            kind,
            type_id,
            width,
            signed,
            two_state,
            real_short,
            count,
            child,
            members,
            node.members.len()
        ));
    }
    Ok((out, names[root].clone()))
}

/// Descriptor tables, C storage type and initialization of `target` (an
/// lvalue of that type) for one container. Initialization leaves change
/// dependencies and notification unset.
fn storage_parts(
    container: &crate::sim::ir::IrContainer,
    target: &str,
) -> Result<(String, &'static str, String), String> {
    if !container.element.is_packed() {
        let (descriptor, root) = value_descriptor(container)?;
        let (ty, init) = match &container.kind {
            IrContainerKind::Dynamic => (
                "llg_dyn_value_array_t",
                format!("    llg_dyn_value_init(&{target}, &{root});\n"),
            ),
            IrContainerKind::Queue { maximum_elements } => (
                "llg_queue_value_array_t",
                format!(
                    "    llg_queue_value_init(&{target}, &{root}, {});\n",
                    maximum_elements
                        .map(|value| format!("{value}ULL"))
                        .unwrap_or_else(|| "UINT64_MAX".to_owned())
                ),
            ),
            IrContainerKind::Associative { key } => (
                "llg_assoc_value_t",
                match key {
                    IrAssocKey::Wildcard => {
                        format!("    llg_assoc_value_init_integral(&{target}, &{root}, 0, 0, 0);\n")
                    }
                    IrAssocKey::Integral {
                        width,
                        signed,
                        two_state,
                    } => format!(
                        "    llg_assoc_value_init_integral(&{target}, &{root}, {}, {}, {});\n",
                        width, *signed as u8, *two_state as u8
                    ),
                    IrAssocKey::String => {
                        format!("    llg_assoc_value_init_string(&{target}, &{root});\n")
                    }
                    IrAssocKey::Handle { object: false } => format!(
                        "    llg_assoc_value_init_integral(&{target}, &{root}, {CLASS_KEY_WIDTH}, 0, 1);\n"
                    ),
                    IrAssocKey::Handle { object: true } => {
                        format!("    llg_assoc_value_init_class(&{target}, &{root});\n")
                    }
                },
            ),
        };
        let init = format!(
            "    llg_value_desc_check(&{root}, {});\n{init}",
            super::constants::c_string_literal(&container.c_name),
        );
        return Ok((descriptor, ty, init));
    }
    let (width, signed, two_state) = container.element.packed().unwrap();
    let init = match &container.kind {
        IrContainerKind::Dynamic => format!(
            "    llg_dyn_init(&{target}, {width}, {}, {});\n",
            signed as u8, two_state as u8
        ),
        IrContainerKind::Queue { maximum_elements } => format!(
            "    llg_queue_init(&{target}, {width}, {}, {}, {});\n",
            signed as u8,
            two_state as u8,
            maximum_elements
                .map(|value| format!("{value}ULL"))
                .unwrap_or_else(|| "UINT64_MAX".to_owned())
        ),
        IrContainerKind::Associative { key } => match key {
            IrAssocKey::Wildcard => format!(
                "    llg_assoc_init_integral(&{target}, {width}, {}, {}, 0, 0, 0);\n",
                signed as u8, two_state as u8
            ),
            IrAssocKey::Integral {
                width: key_width,
                signed: key_signed,
                two_state: key_two_state,
            } => format!(
                "    llg_assoc_init_integral(&{target}, {width}, {}, {}, {key_width}, {}, {});\n",
                signed as u8, two_state as u8, *key_signed as u8, *key_two_state as u8
            ),
            IrAssocKey::String => format!(
                "    llg_assoc_init_string(&{target}, {width}, {}, {});\n",
                signed as u8, two_state as u8
            ),
            IrAssocKey::Handle { object: false } => format!(
                "    llg_assoc_init_integral(&{target}, {width}, {}, {}, {CLASS_KEY_WIDTH}, 0, 1);\n",
                signed as u8, two_state as u8
            ),
            IrAssocKey::Handle { object: true } => format!(
                "    llg_assoc_init_class(&{target}, {width}, {}, {});\n",
                signed as u8, two_state as u8
            ),
        },
    };
    Ok((String::new(), c_type(&container.kind), init))
}

pub(super) fn declaration_and_init(
    container: &crate::sim::ir::IrContainer,
) -> Result<(String, String), String> {
    if !container.is_global_storage() {
        // Activation and per-object storage is created by its owner; only
        // its descriptor tables are model-global.
        return Ok((
            storage_parts(container, &container.c_name)?.0,
            String::new(),
        ));
    }
    let name = &container.c_name;
    let (descriptor, ty, init) = storage_parts(container, name)?;
    let declaration = format!("{descriptor}static {ty} {name};\n");
    let init = format!(
        "{init}    {name}.contents_dependency = &{name}_llg_contents_dep;\n\
         {name}.shape_dependency = &{name}_llg_shape_dep;\n\
         {name}.notify = llg_dependency_notify;\n"
    );
    Ok((declaration, init))
}

/// C storage type, runtime initialization of `target` and the generated
/// `void (*)(void*)` destroy adapter of an activation container.
pub(in crate::sim::emit_c) fn activation_storage(
    container: &crate::sim::ir::IrContainer,
    target: &str,
) -> Result<(&'static str, String, String), String> {
    let (_, ty, init) = storage_parts(container, target)?;
    Ok((ty, init, format!("llg_owned_drop_{ty}")))
}

/// The start of a fixed-array view (SIM-011): its declared default
/// elements, which the runtime stores on use above its dense limit
/// (`llg_dyn_fixed` for packed elements, `llg_dyn_value_fixed` for values).
/// `None` for a view without a fixed size.
pub(in crate::sim::emit_c) fn fixed_view_start(
    container: &crate::sim::ir::IrContainer,
    target: &str,
) -> Option<String> {
    let size = container.initial_size?;
    let start = if container.element.is_packed() {
        "llg_dyn_fixed"
    } else {
        "llg_dyn_value_fixed"
    };
    Some(format!("{start}(&{target}, {size}ULL);"))
}

/// Destroy adapters for the activation container storage types of `model`.
pub(in crate::sim::emit_c) fn activation_drop_helpers(model: &crate::sim::ir::IrModel) -> String {
    activation_drop_types(model)
        .into_iter()
        .map(|ty| {
            let destroy = match ty {
                "llg_dyn_array_t" => "llg_dyn_destroy",
                "llg_queue_t" => "llg_queue_destroy",
                "llg_assoc_t" => "llg_assoc_destroy",
                "llg_dyn_value_array_t" => "llg_dyn_value_destroy",
                "llg_queue_value_array_t" => "llg_queue_value_destroy",
                _ => "llg_assoc_value_destroy",
            };
            format!("static void llg_owned_drop_{ty}(void* p) {{ {destroy}(({ty}*)p); }}\n")
        })
        .collect()
}

/// Storage types that have an `llg_owned_drop_<type>` adapter in `model`.
pub(in crate::sim::emit_c) fn activation_drop_types(
    model: &crate::sim::ir::IrModel,
) -> std::collections::BTreeSet<&'static str> {
    // Call boundaries create fresh storage of a formal's container type,
    // including a static subroutine's (model-storage) formal containers.
    let formal_containers = model
        .funcs
        .iter()
        .flat_map(|function| &function.formals)
        .flat_map(|formal| formal.container.iter().chain(&formal.native_companions))
        .copied()
        .collect::<std::collections::BTreeSet<_>>();
    let mut types = std::collections::BTreeSet::new();
    for (_, container) in model
        .containers
        .iter()
        .enumerate()
        .filter(|(index, container)| {
            !container.is_global_storage() || formal_containers.contains(index)
        })
    {
        let ty = if container.element.is_packed() {
            c_type(&container.kind)
        } else {
            match container.kind {
                IrContainerKind::Dynamic => "llg_dyn_value_array_t",
                IrContainerKind::Queue { .. } => "llg_queue_value_array_t",
                IrContainerKind::Associative { .. } => "llg_assoc_value_t",
            }
        };
        types.insert(ty);
    }
    types
}

pub(super) fn destroy(container: &crate::sim::ir::IrContainer) -> String {
    if !container.is_global_storage() {
        return String::new();
    }
    if !container.element.is_packed() {
        let function = match &container.kind {
            IrContainerKind::Dynamic => "llg_dyn_value_destroy",
            IrContainerKind::Queue { .. } => "llg_queue_value_destroy",
            IrContainerKind::Associative { .. } => "llg_assoc_value_destroy",
        };
        return format!("    {function}(&{});\n", container.c_name);
    }
    format!(
        "    {}_destroy(&{});\n",
        prefix(&container.kind),
        container.c_name
    )
}

fn prefix(kind: &IrContainerKind) -> &'static str {
    match kind {
        IrContainerKind::Dynamic => "llg_dyn",
        IrContainerKind::Queue { .. } => "llg_queue",
        IrContainerKind::Associative { .. } => "llg_assoc",
    }
}

fn c_type(kind: &IrContainerKind) -> &'static str {
    match kind {
        IrContainerKind::Dynamic => "llg_dyn_array_t",
        IrContainerKind::Queue { .. } => "llg_queue_t",
        IrContainerKind::Associative { .. } => "llg_assoc_t",
    }
}

/// The runtime comparison of two whole containers of `container`'s type.
pub(super) fn equality_function(container: &crate::sim::ir::IrContainer) -> &'static str {
    match (&container.kind, container.element.is_packed()) {
        (IrContainerKind::Dynamic, true) => "llg_dyn_equal",
        (IrContainerKind::Dynamic, false) => "llg_dyn_value_equal",
        (IrContainerKind::Queue { .. }, true) => "llg_queue_equal",
        (IrContainerKind::Queue { .. }, false) => "llg_queue_value_equal",
        (IrContainerKind::Associative { .. }, true) => "llg_assoc_equal",
        (IrContainerKind::Associative { .. }, false) => "llg_assoc_value_equal",
    }
}
