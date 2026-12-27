//! Atomic multi-source waits. Runtime descriptors adopt one reference per field.
use super::captures::CapturedValue;
use super::*;

/// The label of a member's read set call at the end of its body, and with
/// `_back` the place before its join that the call returns to.
const DOMAIN_SKIP_LABEL: &str = "_llg_skip_reads";

fn context_for(model: &IrModel, helper: &str) -> Option<IrEventContext> {
    let helpers = model
        .processes
        .iter()
        .flat_map(|process| process.pre_fns.iter())
        .chain(
            model
                .funcs
                .iter()
                .flat_map(|function| function.pre_fns.iter()),
        );
    for pre in helpers {
        match pre {
            IrPreFn::MonEval {
                c_name, context, ..
            }
            | IrPreFn::RealEval {
                c_name, context, ..
            } if c_name == helper => return context.clone(),
            _ => {}
        }
    }
    None
}

fn helper_names(source: &IrWaitSrc) -> Vec<&str> {
    match source {
        IrWaitSrc::Evaluated {
            eval, condition, ..
        }
        | IrWaitSrc::EvaluatedReal {
            eval, condition, ..
        } => std::iter::once(eval.as_str())
            .chain(condition.as_deref())
            .collect(),
        IrWaitSrc::FilteredEvent { condition, .. } => vec![condition.as_str()],
        _ => Vec::new(),
    }
}

impl Frame<'_, '_> {
    fn wait_event_address(&mut self, event: &IrEventRef) -> Result<String, String> {
        let address = self.event_address(event)?;
        // A handle read (container element, class event property) is the
        // address of a statement handle naming the object, never NULL; a
        // null object in it is already the inert form.
        if matches!(event, IrEventRef::Static(_) | IrEventRef::Handle(_)) {
            return Ok(address);
        }
        // A null handle (also an invalid/X array index) is an inert source,
        // not an expression descriptor with a missing evaluator. The runtime
        // snapshots the object before suspension; this handle only borrows it.
        let empty = self.declare("llg_event_t", "null_event", "{ NULL }".to_owned());
        Ok(self.scalar(
            "llg_event_t*",
            format!("({address}) ? ({address}) : &{empty}"),
        ))
    }

    /// Name what a member whose idle turns may be skipped reads and writes,
    /// right before its join (`llg_domain_skip_reads`). A storage this frame
    /// cannot name keeps the member running every turn. The call runs once,
    /// so it stands after the body ([`Frame::domain_skip_tail`]), which
    /// leaves the body's code and the order in which a shared body's record
    /// holds its operands (`model/sharing.rs`) as they are without it.
    fn domain_skip_reads(&mut self, reads: &[IrDependency]) {
        let mut entries = Vec::with_capacity(reads.len());
        for dependency in reads {
            match self.dependency(dependency) {
                Ok(entry) => entries.push(entry),
                Err(_) => return,
            }
        }
        let owner = "LLG_CO_OWNER(ch, llg_proc_t)";
        self.domain_skip_call = Some(if entries.is_empty() {
            format!("llg_domain_skip_reads({owner}, NULL, 0);")
        } else {
            format!(
                "llg_domain_skip_reads({owner}, (const llg_wait_dependency_t[]){{ {} }}, {});",
                entries.join(", "),
                entries.len()
            )
        });
        self.line(format!("goto {DOMAIN_SKIP_LABEL};"));
        self.line(format!("{DOMAIN_SKIP_LABEL}_back: ;"));
    }

    /// The end of a member's body: the call [`Frame::domain_skip_reads`]
    /// jumps to, which returns to the join.
    pub(super) fn domain_skip_tail(&mut self) {
        if let Some(call) = self.domain_skip_call.take() {
            self.line(format!("{DOMAIN_SKIP_LABEL}: ;"));
            self.line(call);
            self.line(format!("goto {DOMAIN_SKIP_LABEL}_back;"));
        }
    }

    pub(super) fn wait_events(&mut self, specs: &[(IrWaitSrc, IrEdge)]) -> Result<(), String> {
        // A clock domain member's one event control is a list of signals
        // (src/sim/execution/domains.rs); its arm joins the domain, and the
        // end of each turn suspends at its resume point.
        let arm = if self.domain_member {
            if self.domain_resume.is_some()
                || specs.is_empty()
                || !specs
                    .iter()
                    .all(|(source, _)| matches!(source, IrWaitSrc::Sig(_)))
            {
                return Err(
                    "internal error: a clock domain member waits on something other than one list of signals"
                        .to_owned(),
                );
            }
            self.domain_resume = self.pending_sites.front().map(|site| site.resume);
            if let Some(reads) = self.domain_skip_reads.take() {
                self.domain_skip_reads(&reads);
            }
            "llg_domain_join"
        } else {
            "llg_arm"
        };
        if specs.is_empty() {
            return self.await_arm(SuspensionOperation::EventWait, "llg_arm_time(self, 0ULL)");
        }
        if specs.len() == 1 {
            match &specs[0] {
                (IrWaitSrc::Sig(name), edge) => {
                    let signal = self.read_lookup(name)?.address;
                    let arm = match edge {
                        IrEdge::Any => format!("{arm}_any(self, (sv4_t*[]){{ {signal} }}, 1)"),
                        IrEdge::Posedge => format!("{arm}_edge(self, {signal}, 1)"),
                        IrEdge::Negedge => format!("{arm}_edge(self, {signal}, 0)"),
                    };
                    return self.await_arm(SuspensionOperation::EventWait, arm);
                }
                (IrWaitSrc::Event(event), _) => {
                    let event = self.event_address(event)?;
                    return self.await_event_arm(
                        SuspensionOperation::EventWait,
                        "event wait",
                        format!("llg_arm_event(self, {event})"),
                    );
                }
                _ => {}
            }
        }
        if specs
            .iter()
            .all(|(source, _)| matches!(source, IrWaitSrc::Sig(_)))
        {
            let entries = specs
                .iter()
                .map(|(source, edge)| {
                    let IrWaitSrc::Sig(name) = source else {
                        unreachable!("all sources were checked as signals")
                    };
                    let signal = self.read_lookup(name)?.address;
                    let edge = match edge {
                        IrEdge::Any => "LLG_EV_ANY",
                        IrEdge::Posedge => "LLG_EV_POSEDGE",
                        IrEdge::Negedge => "LLG_EV_NEGEDGE",
                    };
                    Ok(format!("{{ .sig = {signal}, .kind = {edge} }}"))
                })
                .collect::<Result<Vec<_>, String>>()?;
            let array = self.arm_array(
                "llg_event_spec_t",
                "event_specs",
                entries.len(),
                &entries.join(", "),
            );
            return self.await_arm(
                SuspensionOperation::EventWait,
                format!("{arm}_any_events(self, {array}, {})", entries.len()),
            );
        }
        if specs
            .iter()
            .all(|(source, _)| matches!(source, IrWaitSrc::Event(_)))
        {
            let events = specs
                .iter()
                .map(|(source, _)| {
                    let IrWaitSrc::Event(event) = source else {
                        unreachable!("all sources were checked as events")
                    };
                    self.event_address(event)
                })
                .collect::<Result<Vec<_>, _>>()?;
            let array = self.arm_array(
                "const llg_event_t*",
                "events",
                events.len(),
                &events.join(", "),
            );
            return self.await_event_arm(
                SuspensionOperation::EventWait,
                "event wait",
                format!("llg_arm_events(self, {array}, {})", events.len()),
            );
        }
        if specs
            .iter()
            .all(|(source, _)| matches!(source, IrWaitSrc::Sig(_) | IrWaitSrc::Event(_)))
        {
            let mut entries = Vec::with_capacity(specs.len());
            for (source, edge) in specs {
                let edge = match edge {
                    IrEdge::Any => "LLG_EV_ANY",
                    IrEdge::Posedge => "LLG_EV_POSEDGE",
                    IrEdge::Negedge => "LLG_EV_NEGEDGE",
                };
                entries.push(match source {
                    IrWaitSrc::Sig(name) => format!(
                        "{{ .sig = {}, .kind = {edge}, .ev = NULL }}",
                        self.read_lookup(name)?.address
                    ),
                    IrWaitSrc::Event(event) => format!(
                        "{{ .sig = NULL, .kind = {edge}, .ev = {} }}",
                        self.event_address(event)?
                    ),
                    _ => unreachable!("simple mixed sources were checked"),
                });
            }
            let array = self.arm_array(
                "llg_wait_src_t",
                "wait_sources",
                entries.len(),
                &entries.join(", "),
            );
            return self.await_event_arm(
                SuspensionOperation::EventWait,
                "event wait",
                format!("llg_arm_mixed(self, {array}, {})", entries.len()),
            );
        }
        let array = self.event_specs(specs, true)?;
        self.await_event_arm(
            SuspensionOperation::EventWait,
            "event wait",
            format!("llg_arm_expressions(self, {array}, {})", specs.len()),
        )
    }

    // All user expressions must finish before this returns. The caller must
    // immediately pass these owned context references to a runtime consumer.
    // `arm` marks a consumer that copies the descriptors and their dependency
    // lists during the call (`llg_arm_expressions`), so both may be compound
    // literals in the call expression; otherwise they stay declared storage.
    pub(super) fn event_specs(
        &mut self,
        specs: &[(IrWaitSrc, IrEdge)],
        arm: bool,
    ) -> Result<String, String> {
        if specs.is_empty() {
            return Ok("NULL".to_owned());
        }
        let model = self.ctx.model;
        // Preserve source order and evaluate a shared context's initializers
        // once. All capture owners remain registered until frame publication.
        let mut contexts: Vec<IrEventContext> = Vec::new();
        let mut names = HashMap::new();
        for (source, _) in specs {
            for helper in helper_names(source) {
                if let Some(context) = context_for(model, helper) {
                    if let Some(previous) =
                        contexts.iter().find(|item| item.frame() == context.frame())
                    {
                        if previous != &context {
                            return Err("inconsistent shared event context".to_owned());
                        }
                    } else {
                        names.insert(context.frame(), self.name("event_frame"));
                        contexts.push(context);
                    }
                }
            }
        }
        let mut prepared = Vec::new();
        // An evaluator copy of a local that lives in a shared frame cell
        // would miss other processes' stores: alias the cell and subscribe
        // to it.
        let mut shared_reads: HashMap<_, Vec<String>> = HashMap::new();
        for context in &contexts {
            let mut values = self.prepare_captures(
                context
                    .captures()
                    .iter()
                    .map(|capture| (capture.storage(), capture.initial())),
            )?;
            for ((storage, value), capture) in values.iter_mut().zip(context.captures()) {
                let IrExprKind::LocalRead(name) = capture.initial().kind() else {
                    continue;
                };
                if storage.ownership() != StorageOwnership::Owned
                    || !matches!(storage.kind(), StorageKind::Packed | StorageKind::Real)
                {
                    continue;
                }
                let Some((frame, slot)) = self.shared_cells.get(name).cloned() else {
                    continue;
                };
                if let CapturedValue::Numeric(copy) =
                    std::mem::replace(value, CapturedValue::Shared(frame, slot))
                {
                    self.discard(copy);
                }
                let dependency = self.dependency(&IrDependency::SharedCell {
                    local: name.clone(),
                    real: storage.kind() == StorageKind::Real,
                })?;
                shared_reads
                    .entry(context.frame())
                    .or_default()
                    .push(dependency);
            }
            prepared.push(values);
        }
        let mut retained = Vec::new();
        let mut entries = Vec::new();
        for (source, edge) in specs {
            let edge = match edge {
                IrEdge::Any => "LLG_EV_ANY",
                IrEdge::Posedge => "LLG_EV_POSEDGE",
                IrEdge::Negedge => "LLG_EV_NEGEDGE",
            };
            let mut fields = vec![format!(".kind = {edge}")];
            match source {
                IrWaitSrc::Sig(name) | IrWaitSrc::Real(name) => {
                    let binding = self.read_lookup(name)?;
                    if binding.width == 0 {
                        fields.push(format!(".real_sig = {}, .real = 1", binding.address));
                    } else {
                        fields.push(format!(".sig = {}", binding.address));
                    }
                }
                IrWaitSrc::Event(event) | IrWaitSrc::FilteredEvent { event, .. } => {
                    fields.push(format!(".event = {}", self.wait_event_address(event)?));
                }
                IrWaitSrc::RefFormal { index, real: true } => {
                    fields.push(format!(".real_sig = r{index}, .real = 1"));
                }
                // The runtime fills the whole descriptor (see
                // `llg_ref_wait_spec`).
                IrWaitSrc::RefFormal { index, real: false } => {
                    entries.push(format!("llg_ref_wait_spec(r{index}, {edge})"));
                    continue;
                }
                IrWaitSrc::NativeRefFormal {
                    index,
                    handle: false,
                } => {
                    fields.push(format!(
                        ".sig = llg_dependency_or_never(r{index}->dependency)"
                    ));
                }
                IrWaitSrc::NativeRefFormal {
                    index,
                    handle: true,
                } => {
                    fields.push(format!(".sig = llg_dependency_or_never(d{index})"));
                }
                IrWaitSrc::SharedNative { local, handle } => {
                    let marker = self.shared_native_marker(local, *handle)?;
                    fields.push(format!(".sig = {marker}"));
                }
                IrWaitSrc::Evaluated { eval, reads, .. }
                | IrWaitSrc::EvaluatedReal { eval, reads, .. } => {
                    let field = if matches!(source, IrWaitSrc::EvaluatedReal { .. }) {
                        fields.push(".real = 1".to_owned());
                        "real_eval"
                    } else {
                        "eval"
                    };
                    fields.push(format!(".{field} = {eval}"));
                    let mut dependencies = reads
                        .iter()
                        .map(|item| self.dependency(item))
                        .collect::<Result<Vec<_>, _>>()?;
                    if let Some(cells) = context_for(model, eval)
                        .and_then(|context| shared_reads.get(&context.frame()))
                    {
                        // A read can already name the cell.
                        for cell in cells {
                            if !dependencies.contains(cell) {
                                dependencies.push(cell.clone());
                            }
                        }
                    }
                    if !dependencies.is_empty() {
                        let name = if arm {
                            self.arm_array(
                                "llg_wait_dependency_t",
                                "event_dependencies",
                                dependencies.len(),
                                &dependencies.join(", "),
                            )
                        } else {
                            self.declare_array_init(
                                "llg_wait_dependency_t",
                                "event_dependencies",
                                dependencies.len(),
                                &dependencies.join(", "),
                            )
                        };
                        fields.push(format!(
                            ".dependencies = {name}, .n_dependencies = {}",
                            dependencies.len()
                        ));
                    }
                    if let Some(context) = context_for(model, eval) {
                        let name = &names[&context.frame()];
                        // The context field is declared after all source
                        // expressions have been prepared. Keep its bare name
                        // here so the declaration-time frame-path rewrite can
                        // resolve the block that owns it.
                        fields.push(format!(".eval_context = {name}"));
                        retained.push(name.clone());
                    }
                }
            }
            let condition = match source {
                IrWaitSrc::Evaluated { condition, .. }
                | IrWaitSrc::EvaluatedReal { condition, .. } => condition.as_deref(),
                IrWaitSrc::FilteredEvent { condition, .. } => Some(condition.as_str()),
                _ => None,
            };
            if let Some(condition) = condition {
                fields.push(format!(".condition = {condition}"));
                if let Some(context) = context_for(model, condition) {
                    let name = &names[&context.frame()];
                    fields.push(format!(".condition_context = {name}"));
                    retained.push(name.clone());
                }
            }
            entries.push(format!("{{ {} }}", fields.join(", ")));
        }
        // No generated expression/callback may run in this publication window.
        // Each context field owns a reference, even if two fields share a frame.
        for (context, values) in contexts.iter().zip(prepared) {
            self.publish_captures(&names[&context.frame()], values);
        }
        for name in retained {
            self.line(format!("llg_frame_retain({});", self.access(&name)));
        }
        let entries = entries.join(", ");
        let array = if arm {
            self.arm_array("llg_expr_event_spec_t", "events", specs.len(), &entries)
        } else {
            self.declare_array_init("llg_expr_event_spec_t", "events", specs.len(), &entries)
        };
        for context in &contexts {
            self.line(format!(
                "llg_frame_release({});",
                self.access(&names[&context.frame()])
            ));
        }
        Ok(array)
    }
}
