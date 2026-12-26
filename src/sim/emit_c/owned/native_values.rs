//! Descriptor-backed native aggregate storage (SIM-003).
//!
//! Activation values live in registered value-scope objects, so lexical exit,
//! process cancellation and model close release them; persistent values are
//! model globals initialized at startup and destroyed at close.
use super::*;

/// Name of the root `llg_value_desc_t` of native type `ty`.
pub(in crate::sim::emit_c) fn native_type_descriptor(ty: usize) -> String {
    format!("llg_native_type_{ty}_desc_0")
}

/// Static descriptor tables for every native type, each checked once at startup.
pub(in crate::sim::emit_c) fn native_type_tables(
    model: &IrModel,
) -> Result<(String, String), String> {
    let mut declarations = String::new();
    let mut checks = String::new();
    for (index, ty) in model.native_types.iter().enumerate() {
        let (tables, root) = super::super::containers::value_descriptor_tables(
            ty,
            &format!("llg_native_type_{index}"),
            &format!("native type {index}"),
        )?;
        debug_assert_eq!(root, native_type_descriptor(index));
        declarations.push_str(&tables);
        checks.push_str(&format!(
            "    llg_value_desc_check(&{root}, \"native type {index}\");\n"
        ));
    }
    for value in model
        .native_values
        .iter()
        .filter(|value| is_model_storage(value))
    {
        declarations.push_str(&format!("static llg_native_root_t {};\n", value.c_name));
        checks.push_str(&format!(
            "    llg_native_root_init(&{}, &{});\n",
            value.c_name,
            native_type_descriptor(value.ty)
        ));
        // The contents marker of a value some wait observes.
        if value.marker {
            declarations.push_str(&format!(
                "static sv4_t {}_llg_dep = SV4_EMPTY;\n",
                value.c_name
            ));
            checks.push_str(&format!(
                "    sv4_from_u64_to(&{}_llg_dep, 0, 1, 0);\n",
                value.c_name
            ));
        }
    }
    Ok((declarations, checks))
}

/// Release persistent native values at model close.
pub(in crate::sim::emit_c) fn native_value_teardown(model: &IrModel) -> String {
    model
        .native_values
        .iter()
        .filter(|value| is_model_storage(value))
        .map(|value| {
            let mut teardown = format!("    llg_native_root_destroy(&{});\n", value.c_name);
            if value.marker {
                teardown.push_str(&format!("    sv4_destroy(&{}_llg_dep);\n", value.c_name));
            }
            teardown
        })
        .collect()
}

/// A model-global native value: neither activation nor per-object storage
/// of a class property (SIM-011), which its object creates and releases.
fn is_model_storage(value: &crate::sim::ir::IrNativeValue) -> bool {
    !value.activation && value.class_field.is_none()
}

/// C member of `llg_value_t.value` holding a leaf of this type.
pub(super) fn leaf_member(ty: IrClassFieldType) -> &'static str {
    match ty {
        IrClassFieldType::Packed { .. } => "packed",
        IrClassFieldType::Real { .. } => "real",
        IrClassFieldType::String => "string",
        IrClassFieldType::Chandle => "handle",
    }
}

/// C lvalue of the item `path` selects below the `llg_value_t*` expression
/// `root`, a value of type `ty` (`root` itself for an empty path). Record
/// members and dense fixed arrays index their items; a fixed array whose
/// elements are stored on use (`LLG_VALUE_FIXED_CELLS`) locates the cell,
/// which only a `write` creates.
pub(super) fn item_path(
    root: &str,
    ty: &IrContainerElement,
    path: &[u32],
    write: bool,
) -> Result<String, String> {
    let mut item = root.to_owned();
    let mut level = ty;
    for (depth, step) in path.iter().enumerate() {
        item = if crate::sim::ir::fixed_cells(level) {
            let locator = if write {
                "llg_value_cells_at"
            } else {
                "llg_value_cells_read"
            };
            let base = if depth == 0 { item } else { format!("&{item}") };
            format!("(*{locator}({base}, {step}u))")
        } else if depth == 0 {
            format!("{item}->value.items[{step}]")
        } else {
            format!("{item}.value.items[{step}]")
        };
        level = crate::sim::ir::native_leaf_type(level, std::slice::from_ref(step))
            .ok_or("native item path leaves its value type")?;
    }
    Ok(item)
}

/// [`item_path`] below a value whose type the site does not track: each
/// step asks the runtime (`llg_value_item_at`, which creates an element
/// stored on use).
pub(super) fn item_path_untyped(root: &str, path: &[u32]) -> String {
    let mut item = root.to_owned();
    for (depth, step) in path.iter().enumerate() {
        let base = if depth == 0 { item } else { format!("&{item}") };
        item = format!("(*llg_value_item_at({base}, {step}u))");
    }
    item
}

/// The cell type of the fixed-array item `items` of `root`.
pub(super) fn fixed_item_cell<'a>(
    model: &'a IrModel,
    root: &IrValueItemRoot,
    items: &[u32],
) -> Result<&'a IrContainerElement, String> {
    match fixed_item(model, root, items)? {
        IrContainerElement::FixedArray { element, .. } => Ok(element),
        _ => unreachable!("fixed_item names fixed arrays"),
    }
}

/// The cell count of the fixed-array item at `items` of `root`.
pub(super) fn fixed_item_cells(
    model: &IrModel,
    root: &IrValueItemRoot,
    items: &[u32],
) -> Result<u64, String> {
    match fixed_item(model, root, items)? {
        IrContainerElement::FixedArray { dimensions, .. } => Ok(dimensions
            .iter()
            .map(|(left, right)| i64::from(*left).abs_diff(i64::from(*right)) + 1)
            .product()),
        _ => unreachable!("fixed_item names fixed arrays"),
    }
}

/// The fixed-array item at `items` of `root`.
fn fixed_item<'a>(
    model: &'a IrModel,
    root: &IrValueItemRoot,
    items: &[u32],
) -> Result<&'a IrContainerElement, String> {
    let value = match root {
        IrValueItemRoot::Value(value) => model
            .native_values
            .get(*value)
            .and_then(|value| model.native_types.get(value.ty))
            .ok_or("native value is out of bounds")?,
        IrValueItemRoot::Element(element) => element
            .located_value(model)
            .map_err(|error| error.to_string())?,
        IrValueItemRoot::AssocDefault(container) => {
            &model
                .containers
                .get(*container)
                .ok_or("container index is out of bounds")?
                .element
        }
    };
    match crate::sim::ir::native_leaf_type(value, items) {
        Some(array @ IrContainerElement::FixedArray { .. }) => Ok(array),
        _ => Err("native item path does not name a fixed array".to_owned()),
    }
}

impl Frame<'_, '_> {
    /// Type of native value `index`.
    pub(super) fn native_value_type(&self, index: usize) -> Result<&IrContainerElement, String> {
        let model = self.ctx.model;
        model
            .native_values
            .get(index)
            .and_then(|value| model.native_types.get(value.ty))
            .ok_or_else(|| "native value reference is out of bounds".to_owned())
    }

    /// Create one default-constructed activation value owned by the current
    /// lexical scope and return its `llg_value_t*` expression.
    pub(super) fn new_native_value(&mut self, ty: usize) -> String {
        let root = self.scalar(
            "llg_native_root_t*",
            "(llg_native_root_t*)llg_value_scope_object(llg_value_scope_begin_object(sizeof(llg_native_root_t), llg_native_root_destroy))"
                .to_owned(),
        );
        self.line(format!(
            "llg_native_root_init({root}, &{});",
            native_type_descriptor(ty)
        ));
        format!("(&{root}->value)")
    }

    /// Declare activation value `index` in slot 0 of a new shared frame owned
    /// by the lexical value scope, with each companion container and its two
    /// change markers in the following slots, so fork branches can alias it
    /// (SIM-010).
    pub(super) fn shared_native_value(&mut self, index: usize) -> Result<(), String> {
        let value = self.ctx.model.native_values[index].clone();
        let owner = self.scalar(
            "llg_frame_t**",
            "(llg_frame_t**)llg_value_scope_object(llg_value_scope_begin_object(sizeof(llg_frame_t*), llg_owned_frame_drop))"
                .to_owned(),
        );
        self.line(format!(
            "*{owner} = llg_frame_new({}ULL);",
            1 + 3 * value.companions.len()
        ));
        let root = self.scalar(
            "llg_native_root_t*",
            format!(
                "(llg_native_root_t*)llg_frame_capture_object(*{owner}, 0u, sizeof(llg_native_root_t), llg_native_root_destroy)"
            ),
        );
        self.line(format!(
            "llg_native_root_init({root}, &{});",
            native_type_descriptor(value.ty)
        ));
        self.native_values
            .insert(index, format!("(&{root}->value)"));
        let frame = format!("*{owner}");
        for (offset, container) in value.companions.iter().copied().enumerate() {
            let storage =
                self.new_container_in(container, Some((&frame, 1 + 3 * offset as u32)))?;
            self.containers.insert(container, storage);
        }
        self.shared_cells.insert(
            crate::sim::ir::shared_native_capture_name(index),
            (format!("(*{owner})"), 0),
        );
        Ok(())
    }

    /// Bind shared activation value `index` aliased by slot `slot` of the
    /// branch frame `source`, and its companion containers.
    pub(super) fn bind_shared_native_value(
        &mut self,
        index: usize,
        source: &str,
        slot: u32,
    ) -> Result<(), String> {
        let companions = self.ctx.model.native_values[index].companions.clone();
        let root = self.declare(
            "llg_native_root_t*",
            "capture_native",
            format!("(llg_native_root_t*)llg_frame_object_address({source}, {slot}u)"),
        );
        self.native_values
            .insert(index, format!("(&{root}->value)"));
        if !companions.is_empty() {
            let frame = self.declare(
                "llg_frame_t*",
                "capture_environment",
                format!("llg_frame_slot_frame({source}, {slot}u)"),
            );
            for (offset, container) in companions.into_iter().enumerate() {
                let (ty, _, _) = super::super::containers::activation_storage(
                    &self.ctx.model.containers[container],
                    "",
                )?;
                let pointer = self.declare(
                    &format!("{ty}*"),
                    "capture_container",
                    format!(
                        "({ty}*)llg_frame_object_address({frame}, {}u)",
                        1 + 3 * offset
                    ),
                );
                self.containers.insert(container, format!("(*{pointer})"));
            }
        }
        Ok(())
    }

    /// Declare fresh empty companion containers of activation value
    /// `index` (SIM-007) in the current lexical value scope.
    pub(super) fn declare_native_companions(&mut self, index: usize) -> Result<(), String> {
        for container in self.ctx.model.native_values[index].companions.clone() {
            if self.ctx.model.containers[container].activation {
                let storage = self.new_container(container)?;
                self.containers.insert(container, storage);
            }
        }
        Ok(())
    }

    /// Copy every companion container of native value `src` into `dst`'s.
    pub(super) fn copy_native_companions(&mut self, dst: usize, src: usize) -> Result<(), String> {
        let pairs = self.ctx.model.native_values[dst]
            .companions
            .iter()
            .copied()
            .zip(self.ctx.model.native_values[src].companions.iter().copied())
            .collect::<Vec<_>>();
        for (target, source) in pairs {
            let copy = super::containers::copy_function(&self.ctx.model.containers[target]);
            let target = self.container_name(target)?;
            let source = self.container_name(source)?;
            self.line(format!("{copy}(&{target}, &{source});"));
        }
        Ok(())
    }

    /// Address of native value `index` for an operation that stores into it,
    /// or that may: the store publishes through a `ref` record formal.
    pub(super) fn native_value_address(&mut self, index: usize) -> Result<String, String> {
        self.note_ref_store(index)?;
        self.native_value_read(index)
    }

    /// The object holding class record property `index` (SIM-011): the
    /// explicit handle, or the enclosing method's `this`.
    pub(super) fn class_record_receiver(&self, index: usize) -> Result<String, String> {
        match &self.ctx.model.native_values[index].receiver {
            Some(receiver) => self.plain_handle_code(receiver, 0),
            None => self
                .implicit_receiver()
                .map_err(|_| "class record property used outside its class methods".to_owned()),
        }
    }

    /// Address of native value `index` for an operation that only reads it.
    pub(super) fn native_value_read(&self, index: usize) -> Result<String, String> {
        let value = self
            .ctx
            .model
            .native_values
            .get(index)
            .ok_or("native value reference is out of bounds")?;
        if let Some((class, field)) = value.class_field {
            let receiver = self.class_record_receiver(index)?;
            return Ok(format!(
                "(&((llg_native_root_t*)llg_class_field({receiver}, {class}, {field}, 3)->value.handle)->value)"
            ));
        }
        if value.activation {
            self.native_values
                .get(&index)
                .cloned()
                .ok_or_else(|| "native value used before its lexical declaration".to_owned())
        } else {
            Ok(format!("(&{}.value)", value.c_name))
        }
    }

    /// Store leaf values, evaluated in order, into a fresh value of type `ty`.
    pub(super) fn native_leaves_into(
        &mut self,
        storage: &str,
        ty: usize,
        leaves: &[IrNativeLeafValue],
    ) -> Result<(), String> {
        let root = &self.ctx.model.native_types[ty];
        for leaf in leaves {
            let element = native_leaf_type(root, &leaf.items)
                .ok_or("native leaf path does not select a leaf")?
                .clone();
            let item = item_path(&format!("({storage})"), root, &leaf.items, true)?;
            match (&leaf.value, element) {
                (
                    IrNativeLeafExpr::Packed(value) | IrNativeLeafExpr::Real(value),
                    IrContainerElement::Packed {
                        width,
                        signed,
                        two_state,
                    },
                ) => {
                    let value = self.expression(value)?;
                    let value = self.convert(value, width, signed, two_state, false);
                    self.line(format!(
                        "sv4_copy(&{item}.value.packed, {});",
                        value.address()
                    ));
                    self.discard(value);
                }
                (
                    IrNativeLeafExpr::Packed(value) | IrNativeLeafExpr::Real(value),
                    IrContainerElement::Real { shortreal },
                ) => {
                    let value = self.expression(value)?;
                    let value = self.convert(value, 0, false, false, shortreal);
                    self.line(format!("{item}.value.real = {};", value.real()));
                    self.discard(value);
                }
                (IrNativeLeafExpr::String(value), IrContainerElement::String) => {
                    self.string_assign(&format!("&{item}.value.string"), value)?;
                }
                (IrNativeLeafExpr::Chandle(value), IrContainerElement::Chandle)
                | (IrNativeLeafExpr::Chandle(value), IrContainerElement::Opaque { .. }) => {
                    let value = self.chandle(value)?;
                    self.line(format!("{item}.value.handle = {value};"));
                }
                _ => return Err("native leaf value disagrees with its type".to_owned()),
            }
        }
        Ok(())
    }

    /// `llg_value_t*` of the item selected by a nonempty `path` below a
    /// native value; only a `write` creates an element stored on use.
    pub(super) fn native_value_item(
        &self,
        index: usize,
        path: &[u32],
        write: bool,
    ) -> Result<String, String> {
        let ty = self.native_value_type(index)?;
        self.value_item(
            &format!("({})", self.native_value_read(index)?),
            ty,
            path,
            write,
        )
    }

    /// `llg_value_t*` of the item `path` selects below `root`; only a
    /// `write` creates an element stored on use.
    pub(super) fn value_item_root(
        &mut self,
        root: &IrValueItemRoot,
        path: &[u32],
        write: bool,
    ) -> Result<String, String> {
        match root {
            // The whole value is the container (a mailbox message).
            IrValueItemRoot::Value(value) if path.is_empty() => self.native_value_read(*value),
            IrValueItemRoot::Value(value) => self.native_value_item(*value, path, write),
            // An empty path names a whole nested container element.
            IrValueItemRoot::Element(element) if path.is_empty() => {
                Ok(format!("((llg_value_t*){})", self.chandle(element)?))
            }
            IrValueItemRoot::Element(element) => {
                let ty = element
                    .located_value(self.ctx.model)
                    .map_err(|error| error.to_string())?;
                let element = self.chandle(element)?;
                self.value_item(&format!("((llg_value_t*){element})"), ty, path, write)
            }
            IrValueItemRoot::AssocDefault(container) => {
                let slot = format!(
                    "llg_assoc_value_default_slot(&{})",
                    self.container_name(*container)?
                );
                if path.is_empty() {
                    Ok(slot)
                } else {
                    let ty = &self
                        .ctx
                        .model
                        .containers
                        .get(*container)
                        .ok_or("container index is out of bounds")?
                        .element;
                    self.value_item(&format!("({slot})"), ty, path, write)
                }
            }
        }
    }

    /// `llg_value_t*` of the item selected by a nonempty `path` below the
    /// `llg_value_t*` expression `root` of type `ty`.
    pub(super) fn value_item(
        &self,
        root: &str,
        ty: &IrContainerElement,
        path: &[u32],
        write: bool,
    ) -> Result<String, String> {
        if path.is_empty() {
            return Err("native value item requires an item path".to_owned());
        }
        Ok(format!("&{}", item_path(root, ty, path, write)?))
    }

    /// Address of one leaf payload selected by `path` below a native value;
    /// only a `write` creates an element stored on use.
    pub(super) fn native_value_leaf(
        &self,
        index: usize,
        path: &[u32],
        ty: IrClassFieldType,
        write: bool,
    ) -> Result<String, String> {
        if path.is_empty() {
            return Err("native value leaf requires an item path".to_owned());
        }
        let root = self.native_value_type(index)?;
        let item = item_path(
            &format!("({})", self.native_value_read(index)?),
            root,
            path,
            write,
        )?;
        Ok(format!("&{item}.value.{}", leaf_member(ty)))
    }
}
