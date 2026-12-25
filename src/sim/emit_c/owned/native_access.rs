//! Resolve validated dynamic storage identities at the use site.
use super::native::{NativeBinding, NativeKind};
use super::*;

impl Frame<'_, '_> {
    /// Note that the statement being rendered stores through native value
    /// `value`: a record some wait observes toggles its contents marker, and
    /// a writable `ref` record formal tells its bound element's readers, both
    /// as the store finishes (`publish_touches`).
    pub(super) fn note_ref_store(&mut self, value: usize) -> Result<(), String> {
        self.note_record_store(value)?;
        self.note_formal_store(value)?;
        self.note_rooted_store(value)
    }

    /// When members of record `value` are bound to `ref` formals
    /// ([`crate::sim::ir::IrNativeValue::ref_rooted`]), a store into it
    /// tells those references, whose readers follow nothing else.
    fn note_rooted_store(&mut self, value: usize) -> Result<(), String> {
        if self.ctx.model.native_values[value].ref_rooted {
            let address = self.native_value_read(value)?;
            self.pending_touches
                .push(format!("llg_native_ref_value_stored({address});"));
        }
        Ok(())
    }

    /// The contents marker of native value `value` when some wait observes
    /// it ([`crate::sim::ir::IrNativeValue::marker`]): its own for model
    /// storage; for a class record property the marker of the object it
    /// belongs to, created on demand when `create`.
    pub(super) fn record_marker(
        &self,
        value: usize,
        create: bool,
    ) -> Result<Option<String>, String> {
        let storage = &self.ctx.model.native_values[value];
        if !storage.marker {
            return Ok(None);
        }
        Ok(Some(if storage.class_field.is_some() {
            let receiver = self.class_record_receiver(value)?;
            if create {
                format!("llg_class_handle_dependency({receiver})")
            } else {
                format!("llg_class_record_marker({receiver})")
            }
        } else {
            format!("&{}_llg_dep", storage.c_name)
        }))
    }

    /// While a call binds observed record `value`, or a member of it, to a
    /// `ref` formal, stores through the formal toggle the record's marker:
    /// the callee has only the formal's address, which the runtime matches
    /// to this watch (`llg_native_ref_value_stored`). The call's value
    /// scope ends the watch.
    pub(super) fn watch_ref_record(&mut self, value: usize) -> Result<(), String> {
        let Some(marker) = self.record_marker(value, true)? else {
            return Ok(());
        };
        let root = self.native_value_read(value)?;
        self.line(format!(
            "llg_record_watch_begin((llg_record_watch_t*)llg_value_scope_object(llg_value_scope_begin_object(sizeof(llg_record_watch_t), llg_record_watch_end)), {root}, {marker}, llg_record_changed);"
        ));
        Ok(())
    }

    /// Toggle the contents marker of an observed record as the statement
    /// that stores into it finishes. The toggle settles at the check
    /// (`llg_record_changed`), so a statement that stores several leaves, or
    /// several statements of one turn, wake a waiter once (T1-D11).
    fn note_record_store(&mut self, value: usize) -> Result<(), String> {
        if let Some(marker) = self.record_marker(value, false)? {
            self.pending_touches
                .push(format!("llg_record_changed({marker});"));
        }
        Ok(())
    }

    /// When `value` is a writable `ref` record formal, its bound element's
    /// readers must learn of a store through it: the formal's address is all
    /// the store has, and what it is bound to is known only at run time.
    pub(super) fn note_formal_store(&mut self, value: usize) -> Result<(), String> {
        let Some(function) = self.formal_function() else {
            return Ok(());
        };
        let writable_ref = function.formals.iter().any(|formal| {
            formal.native_value == Some(value) && formal.is_ref() && !formal.is_const_ref()
        });
        if writable_ref {
            let address = self.native_value_read(value)?;
            self.pending_touches
                .push(format!("llg_native_ref_value_stored({address});"));
        }
        Ok(())
    }

    /// [`Self::resolve_lookup`] for a read, which publishes nothing.
    pub(super) fn read_lookup(&mut self, name: &str) -> Result<Binding, String> {
        self.access_read = true;
        let binding = self.resolve_lookup(name);
        self.access_read = false;
        binding
    }

    /// [`Self::native_lookup`] for a read, which publishes nothing.
    pub(super) fn native_read(
        &mut self,
        name: &str,
        kind: NativeKind,
    ) -> Result<NativeBinding, String> {
        self.access_read = true;
        let binding = self.native_lookup(name, kind);
        self.access_read = false;
        binding
    }

    fn access_address(&mut self, name: &str) -> Result<Option<(String, IrClassFieldType)>, String> {
        let reading = std::mem::take(&mut self.access_read);
        let Some(access) = self
            .ctx
            .model
            .native_access(name)
            .map(|(_, access)| access.clone())
        else {
            return Ok(None);
        };
        if let IrNativeAccessKind::ValueItem { value, ty } = access.kind {
            // Every use of a leaf but those read lookups name is a store or
            // hands out the address for one, so no write form can miss this.
            if !reading {
                self.note_ref_store(value)?;
            }
            let address = self.native_value_leaf(value, &access.item_path, ty, !reading)?;
            let c_type = match ty {
                IrClassFieldType::Packed { .. } => "sv4_t*",
                IrClassFieldType::Real { .. } => "double*",
                IrClassFieldType::String => "llg_string_t*",
                IrClassFieldType::Chandle => "void**",
            };
            return Ok(Some((self.scalar(c_type, address), ty)));
        }
        if let IrNativeAccessKind::ElementItem { ty } = access.kind {
            // The locator is re-evaluated at every use: element addresses
            // are borrowed only until the container next changes shape.
            if !reading {
                if let Some(value) = access.receiver.located_native_root() {
                    self.note_ref_store(value)?;
                }
            }
            // A locator that selects the leaf itself (an event element's
            // handle) has no path, nor a value type to walk.
            let receiver_type = if access.item_path.is_empty() {
                None
            } else {
                Some(
                    access
                        .receiver
                        .located_value(self.ctx.model)
                        .map_err(|error| error.to_string())?,
                )
            };
            // A read locates elements stored on use without creating them.
            let outer = std::mem::replace(&mut self.locator_read, reading);
            let element = self.chandle(&access.receiver);
            self.locator_read = outer;
            let element = element?;
            let item = match receiver_type {
                Some(ty) => super::native_values::item_path(
                    &format!("((llg_value_t*){element})"),
                    ty,
                    &access.item_path,
                    !reading,
                )?,
                None => format!("((llg_value_t*){element})"),
            };
            // A locator that selects the leaf itself leaves no path.
            let item = if access.item_path.is_empty() {
                format!("(*{item})")
            } else {
                item
            };
            let c_type = match ty {
                IrClassFieldType::Packed { .. } => "sv4_t*",
                IrClassFieldType::Real { .. } => "double*",
                IrClassFieldType::String => "llg_string_t*",
                IrClassFieldType::Chandle => "void**",
            };
            let address = format!("&{item}.value.{}", super::native_values::leaf_member(ty));
            return Ok(Some((self.scalar(c_type, address), ty)));
        }
        if matches!(
            access.kind,
            IrNativeAccessKind::ClassContainer { .. }
                | IrNativeAccessKind::ClassRecord { .. }
                | IrNativeAccessKind::MailboxCount
                | IrNativeAccessKind::InterfaceStorage { .. }
        ) {
            return Err("a change-marker access is a wait dependency, not storage".to_owned());
        }
        if self.access_stack.iter().any(|active| active == name) || self.access_stack.len() >= 256 {
            return Err("cyclic or excessively deep native storage access".to_owned());
        }
        self.access_stack.push(name.to_owned());
        let receiver = self.chandle(&access.receiver);
        self.access_stack.pop();
        let receiver = receiver?;
        let (address, ty) = match access.kind {
            IrNativeAccessKind::ClassField { class, field } => {
                let ty = self.ctx.model.classes[class].fields[field].ty;
                let (member, kind) = match ty {
                    IrClassFieldType::Packed { .. } => ("packed", 0),
                    IrClassFieldType::Real { .. } => ("real", 1),
                    IrClassFieldType::String => ("string", 2),
                    IrClassFieldType::Chandle => ("handle", 3),
                };
                let lookup = if self.quiet_receivers {
                    "llg_class_field_quiet"
                } else {
                    "llg_class_field"
                };
                (
                    format!("&{lookup}({receiver}, {class}, {field}, {kind})->value.{member}"),
                    ty,
                )
            }
            IrNativeAccessKind::InterfaceMember { interface, member } => {
                let metadata = &self.ctx.model.virtual_interfaces[interface].members[member];
                let site = access.site.as_deref().unwrap_or(name);
                let kind = if metadata.real {
                    "real_member"
                } else {
                    "member"
                };
                (
                    if self.quiet_receivers {
                        format!("llg_vif_{kind}_quiet({receiver}, {interface}, {member})")
                    } else {
                        format!(
                            "llg_vif_{kind}({receiver}, {interface}, {member}, {})",
                            c_string_literal(site)
                        )
                    },
                    if metadata.real {
                        IrClassFieldType::Real {
                            shortreal: metadata.shortreal,
                        }
                    } else {
                        IrClassFieldType::Packed {
                            width: metadata.width,
                            signed: metadata.signed,
                            two_state: metadata.two_state,
                        }
                    },
                )
            }
            // The descriptor slot holding the bound instance's clocking
            // block event object, read as an event handle.
            IrNativeAccessKind::InterfaceEvent { interface, event } => {
                let site = access.site.as_deref().unwrap_or(name);
                (
                    if self.quiet_receivers {
                        format!("llg_vif_event_quiet({receiver}, {interface}, {event})")
                    } else {
                        format!(
                            "llg_vif_event({receiver}, {interface}, {event}, {})",
                            c_string_literal(site)
                        )
                    },
                    IrClassFieldType::Chandle,
                )
            }
            IrNativeAccessKind::ValueItem { .. }
            | IrNativeAccessKind::ElementItem { .. }
            | IrNativeAccessKind::ClassContainer { .. }
            | IrNativeAccessKind::ClassRecord { .. }
            | IrNativeAccessKind::MailboxCount
            | IrNativeAccessKind::InterfaceStorage { .. } => {
                unreachable!("value items, element items and change markers resolve above")
            }
        };
        let c_type = match ty {
            IrClassFieldType::Packed { .. } => "sv4_t*",
            IrClassFieldType::Real { .. } => "double*",
            IrClassFieldType::String => "llg_string_t*",
            IrClassFieldType::Chandle => "void**",
        };
        let address = self.scalar(c_type, address);
        // A failed member access yields the never-changing scratch storage.
        if matches!(access.kind, IrNativeAccessKind::InterfaceMember { .. }) {
            let invalid = if matches!(ty, IrClassFieldType::Real { .. }) {
                "&llg_vif_invalid_real"
            } else {
                "&llg_vif_invalid"
            };
            self.exit_on_failed_access(&format!("{address} == {invalid}"));
        }
        if matches!(access.kind, IrNativeAccessKind::InterfaceEvent { .. }) {
            self.exit_on_failed_access(&format!("{address} == &llg_vif_invalid_event"));
        }
        Ok(Some((address, ty)))
    }

    pub(super) fn resolve_lookup(&mut self, name: &str) -> Result<Binding, String> {
        if let Some((address, ty)) = self.access_address(name)? {
            let (width, signed, two_state, shortreal) = match ty {
                IrClassFieldType::Packed {
                    width,
                    signed,
                    two_state,
                } => (width, signed, two_state, false),
                IrClassFieldType::Real { shortreal } => (0, false, false, shortreal),
                _ => return Err("native object member used as packed storage".to_owned()),
            };
            return Ok(Binding {
                address,
                width,
                signed,
                two_state,
                shortreal,
                automatic: false,
            });
        }
        self.lookup(name)
            .ok_or_else(|| pending(&format!("unresolved local read {name}")))
    }

    pub(super) fn native_access_binding(
        &mut self,
        name: &str,
        kind: NativeKind,
    ) -> Result<Option<NativeBinding>, String> {
        let Some((address, ty)) = self.access_address(name)? else {
            return Ok(None);
        };
        if !matches!(
            (ty, kind),
            (IrClassFieldType::String, NativeKind::String)
                | (IrClassFieldType::Chandle, NativeKind::Chandle)
        ) {
            return Err("native member storage type mismatch".to_owned());
        }
        Ok(Some(NativeBinding {
            address,
            kind,
            automatic: false,
        }))
    }

    pub(super) fn construct_class(&mut self, index: usize) -> Result<String, String> {
        if self.read_only_callback {
            return Err(pending("class construction in read-only callbacks"));
        }
        if self.construction_stack.contains(&index) || self.construction_stack.len() >= 256 {
            return Err("cyclic or excessively deep inline constructor recipe".to_owned());
        }
        let allocation = self.ctx.model.class_allocations[index].clone();
        let result = self.scalar("void*", format!("llg_class_new_{}()", allocation.class));
        self.begin_block(&allocation.body);
        let local = self.native_local(&allocation.local, NativeKind::Chandle);
        self.line(format!("*({}) = {result};", local.address));
        self.construction_stack.push(index);
        for statement in &allocation.body {
            self.statement(statement)?;
        }
        self.construction_stack.pop();
        // cbCreateObj (IEEE 1800-2009 38.36.1): only models generated with
        // the VPI class layouts report constructed objects.
        if !self.ctx.model.vpi_dynamic().classes.is_empty() {
            self.line(format!("llg_vpi_object_created({result});"));
        }
        self.end_block();
        Ok(result)
    }
}

/// The change a store into handle storage must publish when it does not go
/// through `llg_class_handle_store` or a module handle's assignment (task
/// output copy-out, mailbox retrieval, task-form `$cast`; SV 9.4.2).
pub(super) struct HandleStorePublish {
    /// The slot's value before the store.
    previous: String,
    /// Who publishes a changed value.
    publisher: HandlePublisher,
    slot: String,
}

/// The change marker a handle store toggles: a marker expression, or the
/// marker of the object holding a handle property.
enum HandlePublisher {
    Marker(String),
    Property(String),
}

impl Frame<'_, '_> {
    /// The handle `ref` formal whose storage IR address `address` (`r{idx}`)
    /// names in the function being emitted.
    fn handle_ref_formal(&self, address: &str) -> Option<usize> {
        let index = address.strip_prefix('r')?.parse::<usize>().ok()?;
        let formal = self.formal_function()?.formals.get(index)?;
        (formal.chandle && formal.is_ref()).then_some(index)
    }

    /// The change marker a store to handle storage named `name` (a native
    /// local, `*r{idx}` for a handle `ref` formal) publishes, when it is not
    /// a module object or class property: the formal's marker parameter, or
    /// the marker of a fork-shared handle's frame slot (NULL until a wait
    /// observes it, see `llg_frame_opaque_marker`).
    pub(super) fn handle_store_marker(&self, name: &str) -> Option<String> {
        if let Some(index) = name
            .strip_prefix('*')
            .and_then(|formal| self.handle_ref_formal(formal))
        {
            return Some(super::super::model::handle_marker_param(index));
        }
        let (frame, slot) = self.shared_cells.get(name)?;
        (self.bound_native_kind(name) == Some(NativeKind::Chandle))
            .then(|| format!("llg_frame_opaque_marker({frame}, {slot}u, 0)"))
    }

    /// The change marker a handle `ref` actual at IR address `address`
    /// (resolved to `slot`) passes beside its address: a module handle's
    /// marker, the object marker of a class handle property, a forwarded
    /// formal's own marker parameter or a fork-shared handle's slot marker,
    /// allocated now since the callee may wait on it. Other storage (an
    /// activation handle no other process can name) passes NULL.
    pub(super) fn handle_ref_marker(
        &mut self,
        address: &str,
        slot: &str,
    ) -> Result<String, String> {
        if let Some(object) =
            self.ctx.model.objects.iter().find(|object| {
                object.ty.has_change_marker() && slot == format!("&{}", object.c_name)
            })
        {
            return Ok(format!("&{}_llg_dep", object.c_name));
        }
        if let Some(index) = self.handle_ref_formal(address) {
            return Ok(super::super::model::handle_marker_param(index));
        }
        let Some(name) = address.strip_prefix('&') else {
            return Ok("NULL".to_owned());
        };
        if let Some(receiver) = self.class_handle_property_receiver(name)? {
            return Ok(format!("llg_class_handle_dependency({receiver})"));
        }
        if let Some((frame, slot)) = self.shared_cells.get(name).cloned() {
            if self.bound_native_kind(name) == Some(NativeKind::Chandle) {
                return Ok(format!("llg_frame_opaque_marker({frame}, {slot}u, 1)"));
            }
        }
        Ok("NULL".to_owned())
    }

    /// Give class string property access `name` its change marker
    /// (`llg_class_string_dependency`) before a callee waits on the string
    /// through a `ref` formal; other storage is left unchanged.
    pub(super) fn observe_class_string_property(&mut self, name: &str) -> Result<(), String> {
        let Some(access) = self
            .ctx
            .model
            .native_access(name)
            .map(|(_, access)| access.clone())
        else {
            return Ok(());
        };
        let IrNativeAccessKind::ClassField { class, field } = access.kind else {
            return Ok(());
        };
        if self.ctx.model.classes[class].fields[field].ty != IrClassFieldType::String {
            return Ok(());
        }
        let previous = std::mem::replace(&mut self.quiet_receivers, true);
        let receiver = self.chandle(&access.receiver);
        self.quiet_receivers = previous;
        self.line(format!(
            "(void)llg_class_string_dependency({}, {class}, {field});",
            receiver?
        ));
        Ok(())
    }

    /// The receiver of class handle property access `name`, rendered quietly
    /// (the access itself reports a null receiver).
    fn class_handle_property_receiver(&mut self, name: &str) -> Result<Option<String>, String> {
        let Some(access) = self
            .ctx
            .model
            .native_access(name)
            .map(|(_, access)| access.clone())
        else {
            return Ok(None);
        };
        let IrNativeAccessKind::ClassField { class, field } = access.kind else {
            return Ok(None);
        };
        let layout = &self.ctx.model.classes[class].fields[field];
        if layout.ty != IrClassFieldType::Chandle
            || layout.container.is_some()
            || layout.native_value.is_some()
        {
            return Ok(None);
        }
        let previous = std::mem::replace(&mut self.quiet_receivers, true);
        let receiver = self.chandle(&access.receiver);
        self.quiet_receivers = previous;
        Ok(Some(self.scalar("void*", receiver?)))
    }

    /// Capture what a store through `slot` (resolved from IR address
    /// `address`) must publish: a module handle object's change marker, the
    /// marker of the object holding a handle property, or the marker of a
    /// handle `ref` formal or fork-shared handle. Call it before the store;
    /// other handle storage publishes nothing.
    pub(super) fn handle_store_publish(
        &mut self,
        address: &str,
        slot: &str,
    ) -> Result<Option<HandleStorePublish>, String> {
        let publisher = if let Some(object) = self.ctx.model.objects.iter().find(|object| {
            object.ty == IrObjectType::Chandle && slot == format!("&{}", object.c_name)
        }) {
            HandlePublisher::Marker(format!("&{}_llg_dep", object.c_name))
        } else if let Some(marker) = self
            .handle_ref_formal(address)
            .map(super::super::model::handle_marker_param)
            .or_else(|| {
                address
                    .strip_prefix('&')
                    .filter(|name| self.shared_cells.contains_key(*name))
                    .and_then(|name| self.handle_store_marker(name))
            })
        {
            HandlePublisher::Marker(marker)
        } else {
            let Some(name) = address.strip_prefix('&') else {
                return Ok(None);
            };
            // The store itself already reported a null receiver.
            let Some(receiver) = self.class_handle_property_receiver(name)? else {
                return Ok(None);
            };
            HandlePublisher::Property(receiver)
        };
        let previous = self.scalar("void*", format!("*(void**)({slot})"));
        Ok(Some(HandleStorePublish {
            previous,
            publisher,
            slot: slot.to_owned(),
        }))
    }

    /// Publish a store captured by [`Self::handle_store_publish`] if it
    /// changed the handle.
    pub(super) fn finish_handle_store_publish(&mut self, publish: Option<HandleStorePublish>) {
        if let Some(publish) = publish {
            let HandleStorePublish {
                previous,
                publisher,
                slot,
            } = publish;
            // The previous value lets a check drop a change undone before it
            // (T1-D11).
            let publish = match publisher {
                HandlePublisher::Marker(marker) => {
                    format!("llg_handle_changed({marker}, (void* const*)({slot}), {previous});")
                }
                HandlePublisher::Property(receiver) => format!(
                    "llg_class_handle_published({receiver}, (void* const*)({slot}), {previous});"
                ),
            };
            self.line(format!(
                "if (*(void**)({slot}) != {previous}) {{ {publish} }}"
            ));
        }
    }
}
