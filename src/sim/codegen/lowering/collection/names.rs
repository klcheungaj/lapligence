//! Names.

use super::*;

impl<'a> Codegen<'a> {
    /// Readable hierarchy from source components, never from C symbols.
    pub(in super::super) fn source_path(&self, path: &str) -> String {
        self.c_paths.get(path).map_or_else(
            || self.display_path(path).to_owned(),
            |parts| parts.join("."),
        )
    }

    fn storage_source_name(&self, id: NodeId) -> String {
        let mut parts = vec![self.node(id).name.clone()];
        let mut current = self.node(id).parent;
        while let Some(parent) = current {
            let node = self.node(parent);
            if matches!(
                node.kind,
                NodeKind::ModuleInst { .. }
                    | NodeKind::GenScopeArray
                    | NodeKind::GenScope
                    | NodeKind::FuncTask { .. }
                    | NodeKind::ClassDef
                    | NodeKind::Package
            ) && !node.name.is_empty()
            {
                parts.push(match node.kind {
                    NodeKind::ModuleInst { is_top: true, .. } => strip_lib(&node.name),
                    _ => node.name.clone(),
                });
            }
            current = node.parent;
        }
        parts.reverse();
        parts.join(".")
    }

    fn aggregate_storage_label(
        &self,
        mut matches: impl FnMut(&AggregateMemberInfo) -> bool,
    ) -> Option<String> {
        for node in sorted_node_ids(&self.unpacked_aggregates) {
            if let Some(leaf) = self.unpacked_aggregates[&node]
                .leaves
                .iter()
                .find(|leaf| matches(leaf))
            {
                let mut name = self.storage_source_name(node);
                for part in &leaf.path {
                    match part {
                        AggregatePathPart::Member(member) => {
                            name.push('.');
                            name.push_str(member);
                        }
                        AggregatePathPart::Index(index) => name.push_str(&format!("[{index}]")),
                    }
                }
                return Some(name);
            }
        }
        None
    }

    fn signal_source_node(&self, signal: usize) -> Option<NodeId> {
        self.sig_globals
            .unordered()
            .filter_map(|(node, info)| (info.ir == signal).then_some(*node))
            .chain(
                self.static_formals
                    .iter()
                    .chain(self.static_task_locals.iter())
                    .filter_map(|((_, node), info)| (info.ir == signal).then_some(*node)),
            )
            .chain(
                self.proc_local_instances
                    .unordered()
                    .filter_map(|((_, node), info)| {
                        info.static_signal
                            .as_ref()
                            .filter(|info| info.ir == signal)
                            .map(|_| *node)
                    }),
            )
            .min_by_key(|node| node.index())
    }

    pub(in super::super) fn signal_label(&self, signal: usize) -> String {
        self.aggregate_storage_label(|leaf| {
            leaf.signal.as_ref().is_some_and(|info| info.ir == signal)
        })
        .or_else(|| {
            self.model
                .signals
                .get(signal)?
                .hdl_name
                .as_ref()
                .map(|name| name.replace('\u{1f}', "."))
        })
        .or_else(|| {
            self.signal_source_node(signal)
                .map(|node| self.storage_source_name(node))
        })
        .unwrap_or_else(|| "unnamed signal storage".to_owned())
    }

    /// The source spelling of array `array`: its hierarchical name, or that of
    /// the declaration of an array without one (a static class property).
    fn array_label(&self, array: usize) -> Option<String> {
        let storage = self.model.arrays.get(array)?;
        if !storage.hdl_name.is_empty() {
            return Some(storage.hdl_name.replace('\u{1f}', "."));
        }
        self.array_globals
            .unordered()
            .filter_map(|(node, info)| (info.ir == array).then_some(*node))
            .min_by_key(|node| node.index())
            .map(|node| self.storage_source_name(node))
    }

    /// Diagnostic spelling of canonical storage, including source array bounds.
    pub(in super::super) fn dependency_label(&self, dependency: &IrDependency) -> String {
        match dependency {
            IrDependency::Scalar(name) | IrDependency::Real(name) => self
                .model
                .signals
                .iter()
                .position(|signal| signal.c_name == *name)
                .map_or_else(
                    || "unnamed signal storage".to_owned(),
                    |signal| self.signal_label(signal),
                ),
            IrDependency::PackedRange {
                storage,
                lsb,
                width,
            } => {
                // A writer-analysis row interval names flattened cells.
                if let IrDependency::ArrayContents(array) = storage.as_ref() {
                    let cell = |index: u64| {
                        self.dependency_label(&IrDependency::ArrayElement {
                            array: *array,
                            index,
                        })
                    };
                    let first = u64::from(*lsb);
                    let last = first + u64::from(*width).saturating_sub(1);
                    return format!("{} through {}", cell(first), cell(last));
                }
                let ranges = match storage.as_ref() {
                    IrDependency::Scalar(name) => self
                        .model
                        .signals
                        .iter()
                        .position(|signal| signal.c_name == *name)
                        .and_then(|signal| {
                            sorted_node_ids(&self.unpacked_aggregates)
                                .into_iter()
                                .find_map(|node| {
                                    self.unpacked_aggregates[&node]
                                        .leaves
                                        .iter()
                                        .find(|leaf| {
                                            leaf.signal
                                                .as_ref()
                                                .is_some_and(|info| info.ir == signal)
                                        })
                                        .map(|leaf| leaf.member.packed_ranges.as_slice())
                                })
                                .or_else(|| {
                                    self.signal_source_node(signal)
                                        .and_then(|node| self.db.packed_dimensions(node))
                                })
                        }),
                    IrDependency::ArrayElement { array, .. } => self
                        .array_globals
                        .unordered()
                        .filter_map(|(node, info)| (info.ir == *array).then_some(*node))
                        .min_by_key(|node| node.index())
                        .and_then(|node| self.db.packed_dimensions(node)),
                    _ => None,
                };
                let range = ranges.and_then(|dimensions| match dimensions {
                    [range] => Some(range),
                    _ => None,
                });
                let (base, direction) = range.map_or((i128::from(*lsb), "+"), |range| {
                    if range.left >= range.right {
                        (range.right + i128::from(*lsb), "+")
                    } else {
                        (range.right - i128::from(*lsb), "-")
                    }
                });
                let label = self.dependency_label(storage);
                if ranges.is_some_and(|ranges| ranges.len() > 1) {
                    return format!("{label} (packed bits {lsb} +: {width})");
                }
                if *width == 1 {
                    format!("{label}[{base}]")
                } else {
                    format!("{label}[{base} {direction}: {width}]")
                }
            }
            IrDependency::ArrayElement { array, index } => self
                .model
                .arrays
                .get(*array)
                .and_then(|storage| {
                    let element = storage.waveform_element_name(*index)?;
                    let name = self.array_label(*array)?;
                    Some(format!("{name}{}", &element[storage.hdl_name.len()..]))
                })
                .unwrap_or_else(|| "unnamed array element".to_owned()),
            IrDependency::ArrayContents(array) => self
                .array_label(*array)
                .unwrap_or_else(|| "unnamed array storage".to_owned()),
            IrDependency::ContainerContents(container)
            | IrDependency::ContainerShape(container) => {
                let name = self
                    .container_globals
                    .unordered()
                    .filter_map(|(node, info)| (info.ir == *container).then_some(*node))
                    .min_by_key(|node| node.index())
                    .map_or_else(
                        || "unnamed container storage".to_owned(),
                        |node| self.storage_source_name(node),
                    );
                if matches!(dependency, IrDependency::ContainerShape(_)) {
                    let method = if self
                        .model
                        .containers
                        .get(*container)
                        .is_some_and(|container| {
                            matches!(container.kind, IrContainerKind::Associative { .. })
                        }) {
                        "num"
                    } else {
                        "size"
                    };
                    format!("{name}.{method}()")
                } else {
                    name
                }
            }
            IrDependency::SharedCell { .. } | IrDependency::SharedNative { .. } => {
                "fork-shared automatic storage".to_owned()
            }
            IrDependency::RefFormal { .. } | IrDependency::NativeRefFormal { .. } => {
                "`ref` formal storage".to_owned()
            }
            IrDependency::NativeAccess(_) => {
                "class property or interface member storage".to_owned()
            }
            IrDependency::NativeValue(value) => self.native_value_layouts.get(value).map_or_else(
                || "static record storage".to_owned(),
                |node| self.storage_source_name(*node),
            ),
            IrDependency::Object(object) => self
                .aggregate_storage_label(|leaf| leaf.object == Some(*object))
                .or_else(|| {
                    self.object_globals
                        .unordered()
                        .filter_map(|(node, index)| (*index == *object).then_some(*node))
                        .chain(
                            self.static_string_formals
                                .iter()
                                .chain(self.static_string_task_locals.iter())
                                .filter_map(|((_, node), index)| {
                                    (*index == *object).then_some(*node)
                                }),
                        )
                        .min_by_key(|node| node.index())
                        .map(|node| self.storage_source_name(node))
                })
                .unwrap_or_else(|| "unnamed object storage".to_owned()),
        }
    }

    pub(in super::super) fn display_path<'p>(&'p self, path: &'p str) -> &'p str {
        self.display_paths.get(path).map_or(path, String::as_str)
    }

    /// `%m` text for a call at `node` lowered in `path` (SV 21.2.1.6): the
    /// hierarchical name of the nearest enclosing named scope, so named
    /// blocks and subroutines extend the instance or generate-block path.
    /// Code in a class method extends the class's name (decision S99-D10).
    /// When the call's parents do not lead back to `path`'s own scope (for
    /// example code shared from a package), the scope path alone is the
    /// conservative answer.
    pub(in super::super) fn format_scope(&self, path: &str, node: NodeId) -> String {
        if let Some(name) = self.class_member_scope(path, node) {
            return name;
        }
        let mut text = self.display_path(path).to_owned();
        text.push_str(&self.named_scope_suffix(path, node));
        text
    }

    /// The `%m` name of `node` inside a class method: the class's scope name
    /// followed by the method and the named blocks around `node`
    /// (`C.f`, `p.D.g`, `tb.L.k`), or `None` when `node` is not class code.
    fn class_member_scope(&self, path: &str, node: NodeId) -> Option<String> {
        let scope = self.scope_nodes.get(path).copied();
        let mut current = self.node(node).parent;
        while let Some(id) = current {
            if Some(id) == scope {
                return None;
            }
            if self.class_nodes.contains_key(&id) {
                let mut name = self.class_scope_name(id);
                name.push_str(&self.named_suffix_below(id, node));
                return Some(name);
            }
            current = self.node(id).parent;
        }
        None
    }

    /// A class's name prefixed by the scopes that declare it: enclosing
    /// classes, then the package (`p.D`, as package subroutines are named)
    /// or the module instance; a compilation-unit class has its own name.
    fn class_scope_name(&self, class: NodeId) -> String {
        let mut parts = vec![strip_lib(&self.node(class).name).to_string()];
        let mut current = self.db.class_declaring_scope(class);
        while let Some(id) = current {
            if self.class_nodes.contains_key(&id) {
                parts.push(strip_lib(&self.node(id).name).to_string());
                current = self.db.class_declaring_scope(id);
                continue;
            }
            match self.kind(id) {
                NodeKind::Package => parts.push(strip_lib(&self.node(id).name).to_string()),
                NodeKind::ModuleInst { .. } | NodeKind::GenScope => {
                    parts.push(self.instance_display_path(id))
                }
                _ => {}
            }
            break;
        }
        parts.reverse();
        parts.join(".")
    }

    /// The `.name` components of the named blocks and subroutines between
    /// `node` and the scope of `path`, outermost first; empty when the parents
    /// of `node` do not lead back to that scope.
    pub(in super::super) fn named_scope_suffix(&self, path: &str, node: NodeId) -> String {
        match self.scope_nodes.get(path) {
            Some(&scope) => self.named_suffix_below(scope, node),
            None => String::new(),
        }
    }

    /// [`Self::named_scope_suffix`] for an explicit scope node.
    pub(in super::super) fn named_suffix_below(&self, scope: NodeId, node: NodeId) -> String {
        let mut names: Vec<String> = Vec::new();
        let mut current = self.node(node).parent;
        // Subroutines do not nest, so a subroutine above the first one is the
        // prototype that owns an out-of-block (`extern`) method body.
        let mut in_subroutine = false;
        while let Some(id) = current {
            if id == scope {
                let mut text = String::new();
                for name in names.iter().rev() {
                    text.push('.');
                    text.push_str(name);
                }
                return text;
            }
            // A named fork's scope is its target block; the fork statement
            // itself is unnamed (SV 9.3.4 names both block kinds).
            let name = match self.kind(id) {
                NodeKind::FuncTask { .. } if in_subroutine => "",
                NodeKind::FuncTask { .. } => {
                    in_subroutine = true;
                    &self.node(id).name
                }
                NodeKind::Stmt(StmtKind::Begin) => &self.node(id).name,
                NodeKind::Stmt(StmtKind::Fork {
                    target: Some(target),
                    ..
                }) => &self.node(*target).name,
                _ => "",
            };
            if !name.is_empty() {
                names.push(strip_lib(name).to_string());
            }
            current = self.node(id).parent;
        }
        String::new()
    }

    /// `%l` text for code owned by `scope` (SV §33.7): `library.cell` of the
    /// nearest enclosing instance's bound definition, or `library.$unit`
    /// outside a design element, matching the frontend formatter. Captured
    /// databases always carry the library; synthetic ones fall back to the
    /// default library name.
    pub(in super::super) fn library_binding(&self, scope: NodeId) -> String {
        const DEFAULT_SOURCE_LIBRARY: &str = "work";
        let mut current = Some(scope);
        while let Some(id) = current {
            let library = self.db.source_library(id).unwrap_or(DEFAULT_SOURCE_LIBRARY);
            if let NodeKind::ModuleInst { def_name, .. } = self.kind(id) {
                return format!("{library}.{}", strip_lib(def_name));
            }
            if self.is_runtime_environment(id) {
                return format!("{library}.$unit");
            }
            current = self.node(id).parent;
        }
        format!("{DEFAULT_SOURCE_LIBRARY}.$unit")
    }

    pub(in super::super) fn c_path_ident(&self, path: &str) -> String {
        match self.c_paths.get(path) {
            Some(parts) => path_ident(&parts.iter().map(String::as_str).collect::<Vec<_>>()),
            None => ident(path),
        }
    }

    pub(in super::super) fn c_name(&self, prefix: &str, path: &str, names: &[&str]) -> String {
        let mut parts = match self.c_paths.get(path) {
            Some(parts) => parts.iter().map(String::as_str).collect::<Vec<_>>(),
            None => vec![path],
        };
        parts.extend_from_slice(names);
        scoped_name(prefix, &parts)
    }

    pub(in super::super) fn global_name(&self, path: &str, name: &str) -> String {
        if self.c_paths.contains_key(path) {
            self.c_name("G", path, &[name])
        } else {
            global_name(path, name)
        }
    }

    pub(in super::super) fn real_global_name(&self, path: &str, name: &str) -> String {
        if self.c_paths.contains_key(path) {
            self.c_name("D", path, &[name])
        } else {
            real_global_name(path, name)
        }
    }

    pub(in super::super) fn event_global_name(&self, path: &str, name: &str) -> String {
        if self.c_paths.contains_key(path) {
            self.c_name("E", path, &[name])
        } else {
            event_global_name(path, name)
        }
    }

    /// `lib@`-stripped name of a signal, with its scope path when available
    /// (`"tb.bus"`, `"tb.u0.bus"`).
    pub(super) fn display_name(&self, id: NodeId) -> String {
        let node = self.node(id);
        match node.parent {
            Some(p) => {
                if self.is_runtime_environment(p) {
                    let namespace = if self.is_compilation_unit(p) {
                        crate::core::db::COMPILATION_UNIT_NAME.to_string()
                    } else {
                        strip_lib(&self.node(p).name)
                    };
                    return format!("{namespace}::{}", node.name);
                }
                let scope = self.db.instance_path(p);
                if scope.is_empty() {
                    strip_lib(&node.name)
                } else {
                    format!("{}.{}", scope, node.name)
                }
            }
            None => strip_lib(&node.name),
        }
    }

    /// How a located lowering message names a driver site: its kind and
    /// scoped name, or its kind and scope when the site has no name of its
    /// own (a continuous assignment, an unnamed gate), where
    /// [`Self::display_name`] would end in an empty component.
    pub(super) fn driver_site_label(&self, id: NodeId) -> String {
        let node = self.node(id);
        let kind = match node.kind {
            NodeKind::ContAssign { .. } => "continuous assignment",
            NodeKind::Port { .. } => "port",
            NodeKind::Gate { .. } => "gate",
            _ => "driver",
        };
        match node.parent {
            Some(parent) if node.name.is_empty() => {
                format!(
                    "{kind} in `{}`",
                    self.source_path(&self.scope_path_of(parent))
                )
            }
            _ => format!("{kind} `{}`", self.display_name(id)),
        }
    }

    /// Full HDL hierarchy for waveform metadata, with ASCII unit-separator
    /// bytes between components.  The separator is not legal inside a source
    /// identifier, unlike `.`, so an escaped identifier such as `\a.b` cannot
    /// be mistaken for two scopes by the C waveform runtime.  Generate-scope
    /// spelling is retained verbatim (`g[0]`, not `g_0_`).
    pub(in super::super) fn waveform_name_for(&self, id: NodeId) -> String {
        self.waveform_name(id)
    }

    pub(super) fn waveform_name(&self, id: NodeId) -> String {
        self.hierarchy_name(id, false).join("\u{1f}")
    }

    /// The number of each unnamed block a dump shows, in one pass on the
    /// first request: an unnamed block that declares variables is a scope
    /// `unnamed$$_N`, numbered in source order (node order) from zero under
    /// its enclosing named scope; one without declarations is no scope.
    fn wave_unnamed_blocks(&self) -> &HashMap<NodeId, u32> {
        self.wave_unnamed_blocks.get_or_init(|| {
            let mut numbers = HashMap::new();
            let mut next = HashMap::<Option<NodeId>, u32>::new();
            for id in self.db.node_ids() {
                let node = self.node(id);
                let declares = matches!(node.kind, NodeKind::Stmt(StmtKind::Begin))
                    && node.name.is_empty()
                    && node.children.iter().any(|item| {
                        self.node(*item).parent == Some(id)
                            && matches!(
                                self.kind(*item),
                                NodeKind::Var { .. }
                                    | NodeKind::Array { .. }
                                    | NodeKind::NamedEvent
                            )
                    });
                if !declares {
                    continue;
                }
                let named_scope =
                    std::iter::successors(node.parent, |scope| self.node(*scope).parent).find(
                        |scope| {
                            let scope = self.node(*scope);
                            !scope.name.is_empty()
                                || !matches!(
                                    scope.kind,
                                    NodeKind::Stmt(_) | NodeKind::Process { .. }
                                )
                        },
                    );
                let number = next.entry(named_scope).or_insert(0);
                numbers.insert(id, *number);
                *number += 1;
            }
            numbers
        })
    }

    /// Waveform identity of a declaration or scope below an instance: its
    /// hierarchy name with block and subroutine scopes, and the kind of each
    /// scope above the last name component (for a scope `id` itself, also
    /// its own kind). `None` for what a dump does not show: anything outside
    /// the instance tree (packages, classes) or inside an automatic
    /// subroutine, whose scope has no storage to show.
    pub(in super::super) fn wave_scoped_name(&self, id: NodeId) -> Option<(String, String)> {
        let mut parts = Vec::new();
        let mut kinds = Vec::new();
        let unnamed = self.wave_unnamed_blocks();
        let scope_part = |scope_id: NodeId| -> Option<(String, char)> {
            let scope = self.node(scope_id);
            let kind = match scope.kind {
                NodeKind::ModuleInst { .. } | NodeKind::GenScope => 'm',
                NodeKind::Stmt(StmtKind::Begin) if self.db.is_fork_block(scope_id) => 'k',
                NodeKind::Stmt(StmtKind::Begin) => 'b',
                NodeKind::FuncTask { is_task: true, .. } => 't',
                NodeKind::FuncTask { .. } => 'f',
                _ => return None,
            };
            Some(match scope.kind {
                NodeKind::ModuleInst { is_top: true, .. } => {
                    (strip_lib(&scope.name).to_string(), kind)
                }
                _ if !scope.name.is_empty() => (scope.name.clone(), kind),
                // The capital letter tells the writer not to escape the `$`
                // of a name no source identifier can collide with.
                _ => match unnamed.get(&scope_id) {
                    Some(index) => (format!("unnamed$$_{index}"), kind.to_ascii_uppercase()),
                    None => (String::new(), kind),
                },
            })
        };
        match scope_part(id) {
            Some((name, _)) if name.is_empty() => return None,
            Some((name, kind)) => {
                parts.push(name);
                kinds.push(kind);
            }
            None => parts.push(self.node(id).name.clone()),
        }
        let mut current = self.node(id).parent;
        let mut reached_instance = matches!(self.kind(id), NodeKind::ModuleInst { .. });
        while let Some(scope_id) = current {
            let scope = self.node(scope_id);
            if let NodeKind::FuncTask {
                automatic: true, ..
            } = scope.kind
            {
                return None;
            }
            if self.is_runtime_environment(scope_id) {
                return None;
            }
            if let Some((name, kind)) = scope_part(scope_id) {
                if !name.is_empty() {
                    parts.push(name);
                    kinds.push(kind);
                }
                reached_instance |= matches!(scope.kind, NodeKind::ModuleInst { .. });
            }
            current = scope.parent;
        }
        if !reached_instance {
            return None;
        }
        parts.reverse();
        kinds.reverse();
        Some((parts.join("\u{1f}"), kinds.into_iter().collect()))
    }

    /// Warn at each model array that waveform dumps leave out for its size
    /// ([`crate::sim::ir::LLG_MAX_WAVE_ARRAY_CELLS`]), in array order.
    pub(in super::super) fn warn_undumped_arrays(&mut self, model: &IrModel) {
        let mut declarations = HashMap::<usize, NodeId>::new();
        for (node, info) in self.array_globals.unordered() {
            let entry = declarations.entry(info.ir).or_insert(*node);
            *entry = (*entry).min(*node);
        }
        for (index, array) in model.arrays.iter().enumerate() {
            if !array.is_model_storage() || array.hdl_name.is_empty() || array.waveform_dumped() {
                continue;
            }
            let message = format!(
                "array `{}` has {} cells, more than the {} cells waveforms dump of one \
                 array (LLG_MAX_WAVE_ARRAY_CELLS): it is left out of waveform dumps",
                array.hdl_name.replace('\u{1f}', "."),
                array.total,
                crate::sim::ir::LLG_MAX_WAVE_ARRAY_CELLS
            );
            match declarations.get(&index) {
                Some(node) => self.warn_at(*node, message),
                None => self.warnings.push(message),
            }
        }
    }

    /// Fill the model's table of dumped static variables, once every
    /// declaration is known. Sorted: the storage maps have no stable order.
    pub(in super::super) fn collect_wave_variables(&self, model: &mut IrModel) {
        use crate::sim::ir::{IrWaveStorage, IrWaveVariable};
        let mut variables = Vec::new();
        let mut signal = |node: NodeId, ir: usize| {
            if let Some((name, scopes)) = self.wave_scoped_name(node) {
                variables.push(IrWaveVariable::new(IrWaveStorage::Signal(ir), name, scopes));
            }
        };
        for ((_, node), info) in self.proc_local_instances.unordered() {
            if let (NodeKind::Var { .. }, Some(info)) = (self.kind(*node), &info.static_signal) {
                signal(*node, info.ir);
            }
        }
        for ((_, node), info) in self.static_formals.iter().chain(&self.static_task_locals) {
            if !matches!(self.kind(*node), NodeKind::Array { .. }) {
                signal(*node, info.ir);
            }
        }
        for (node, ir) in &self.wave_subroutine_statics {
            signal(*node, *ir);
        }
        for (declaration, ir, suffix) in &self.wave_block_records {
            if let Some((mut name, mut scopes)) = self.wave_scoped_name(*declaration) {
                // Each member path level below the record is a scope, and
                // the record itself is one: `blk.r.a`.
                scopes.extend(suffix.matches('\u{1f}').map(|_| 'b'));
                name.push_str(suffix);
                variables.push(IrWaveVariable::new(
                    IrWaveStorage::Signal(*ir),
                    name,
                    scopes,
                ));
            }
        }
        for (declaration, info) in &self.event_globals {
            if self.db.variable_lifetime(*declaration) == VariableLifetime::Automatic {
                continue;
            }
            if let Some((name, scopes)) = self.wave_scoped_name(*declaration) {
                variables.push(IrWaveVariable::new(
                    IrWaveStorage::Event(info.ir),
                    name,
                    scopes,
                ));
            }
        }
        variables
            .sort_by(|left, right| (&left.name, left.storage).cmp(&(&right.name, right.storage)));
        variables.dedup_by(|left, right| left.name == right.name);
        model.wave_variables = variables;
    }

    /// Dotted hierarchical name of an assertion-control selector target
    /// (SV 20.11-20.12): instance and generate scopes as in waveform names,
    /// plus the named blocks and subroutines that also name assertion
    /// scopes (see [`Self::format_scope`]).
    pub(in super::super) fn assertion_selector_name(&self, id: NodeId) -> String {
        self.hierarchy_name(id, true).join(".")
    }

    fn hierarchy_name(&self, id: NodeId, named_blocks: bool) -> Vec<String> {
        let root_name = match self.kind(id) {
            NodeKind::ModuleInst { is_top: true, .. } => strip_lib(&self.node(id).name),
            _ => self.node(id).name.clone(),
        };
        let mut parts = vec![root_name];
        let mut current = self.node(id).parent;
        while let Some(scope_id) = current {
            let scope = self.node(scope_id);
            if matches!(scope.kind, NodeKind::GenScopeArray) {
                // A loop generate block's instances are scopes `g[0]`,
                // `g[1]` of the enclosing scope (IEEE 1800-2009 27.4), as
                // `%m` prints them; the loop construct itself adds no level
                // to waveform names (S47-D10) or assertion selectors.
                current = scope.parent;
                continue;
            }
            if matches!(
                scope.kind,
                NodeKind::ModuleInst { .. } | NodeKind::GenScopeArray | NodeKind::GenScope
            ) {
                // A frontend can library-qualify top design units (`work@tb`).
                // Other name components are source identifiers, where
                // `@` is legal in an escaped spelling and must be preserved.
                let name = match &scope.kind {
                    NodeKind::ModuleInst { is_top: true, .. } => strip_lib(&scope.name),
                    _ => scope.name.clone(),
                };
                if !name.is_empty() {
                    parts.push(name);
                }
            } else if named_blocks
                && matches!(
                    scope.kind,
                    NodeKind::Stmt(StmtKind::Begin) | NodeKind::FuncTask { .. }
                )
            {
                if !scope.name.is_empty() {
                    parts.push(strip_lib(&scope.name).to_string());
                }
            } else if self.is_runtime_environment(scope_id) {
                let name = if self.is_compilation_unit(scope_id) {
                    crate::core::db::COMPILATION_UNIT_NAME
                } else {
                    scope.name.as_str()
                };
                if !name.is_empty() {
                    parts.push(name.to_owned());
                }
            }
            current = scope.parent;
        }
        parts.reverse();
        parts
    }

    /// Resolve a `$dumpvars` argument to the owned HDL identity used by the
    /// waveform catalog.  This deliberately consumes semantic targets rather
    /// than reconstructing a path from a generated C name.
    pub(in super::super) fn waveform_selection_name(&self, node: NodeId) -> Result<String, String> {
        match self.kind(node) {
            NodeKind::Expr(ExprKind::ScopeRef { target }) => self.waveform_selection_name(*target),
            NodeKind::Expr(ExprKind::Ref { target }) => target
                .map(|target| self.waveform_selection_name(target))
                .unwrap_or_else(|| {
                    Err(format!(
                        "`$dumpvars` reference `{}` has no resolved target",
                        self.node(node).name
                    ))
                }),
            NodeKind::Expr(ExprKind::HierPath { refs, .. }) => refs
                .iter()
                .rev()
                .flatten()
                .next()
                .copied()
                .map(|target| self.waveform_selection_name(target))
                .unwrap_or_else(|| {
                    Err(format!(
                        "`$dumpvars` hierarchy `{}` has no resolved target",
                        self.node(node).name
                    ))
                }),
            NodeKind::Expr(ExprKind::Cast { operand, .. }) => {
                self.waveform_selection_name(*operand)
            }
            NodeKind::Expr(ExprKind::ArraySelect { base, indices }) => {
                let target = self.waveform_array_target(*base).ok_or_else(|| {
                    format!(
                        "cannot resolve `$dumpvars` array selection `{}`",
                        self.node(node).name
                    )
                })?;
                let info = self.array_of(*base).ok_or_else(|| {
                    format!(
                        "array `{}` is not represented in the waveform catalog",
                        self.node(target).name
                    )
                })?;
                if indices.len() != info.dims.len() {
                    return Err(format!(
                        "`$dumpvars` array selection `{}` requires {} declared indices",
                        self.node(target).name,
                        info.dims.len()
                    ));
                }
                let mut name = self.waveform_name(target);
                for (dimension, index) in indices.iter().enumerate() {
                    let value = self.eval_bound_i128(*index).map_err(|error| {
                        format!(
                            "`$dumpvars` array index for `{}` must be a resolved constant: {error}",
                            self.node(target).name
                        )
                    })?;
                    let (left, right) = info.dims.get(dimension).copied().ok_or_else(|| {
                        format!(
                            "internal error while resolving `$dumpvars` array `{}`",
                            self.node(target).name
                        )
                    })?;
                    let low = i128::from(left.min(right));
                    let high = i128::from(left.max(right));
                    if value < low || value > high {
                        return Err(format!(
                            "`$dumpvars` array index {value} for `{}` is outside declared bounds [{left}:{right}]",
                            self.node(target).name
                        ));
                    }
                    name.push('[');
                    name.push_str(&value.to_string());
                    name.push(']');
                }
                Ok(name)
            }
            NodeKind::ModuleInst { .. }
            | NodeKind::GenScopeArray
            | NodeKind::GenScope
            | NodeKind::Port { .. }
            | NodeKind::Net { .. } => Ok(self.waveform_name(node)),
            NodeKind::Var { .. } | NodeKind::Array { .. } | NodeKind::NamedEvent => Ok(self
                .wave_scoped_name(node)
                .map_or_else(|| self.waveform_name(node), |(name, _)| name)),
            NodeKind::FuncArg { .. }
            | NodeKind::FuncTask { .. }
            | NodeKind::Stmt(StmtKind::Begin | StmtKind::Fork { .. }) => self
                .wave_scoped_name(node)
                .map(|(name, _)| name)
                .ok_or_else(|| {
                    format!(
                        "`$dumpvars` argument `{}` has no VCD/FST scope: llg dumps static \
                         block and subroutine storage below an instance",
                        self.node(node).name
                    )
                }),
            _ => Err(format!(
                "`$dumpvars` argument `{}` is not a scope or dumpable storage reference",
                self.node(node).name
            )),
        }
    }

    /// The dotted source path of a `$dumpvars` argument that names a variable,
    /// net or array element rather than a scope; its waveform name must then
    /// match waveform storage (S47-D9). Named blocks are kept in this path,
    /// unlike waveform names, so a diagnostic shows the declaration.
    pub(in super::super) fn waveform_selection_variable(&self, node: NodeId) -> Option<String> {
        match self.kind(node) {
            NodeKind::Expr(ExprKind::ScopeRef { target }) => {
                self.waveform_selection_variable(*target)
            }
            NodeKind::Expr(ExprKind::Ref { target }) => {
                target.and_then(|target| self.waveform_selection_variable(target))
            }
            NodeKind::Expr(ExprKind::HierPath { refs, .. }) => refs
                .iter()
                .rev()
                .flatten()
                .next()
                .and_then(|target| self.waveform_selection_variable(*target)),
            NodeKind::Expr(ExprKind::Cast { operand, .. }) => {
                self.waveform_selection_variable(*operand)
            }
            NodeKind::Expr(ExprKind::ArraySelect { base, .. }) => self
                .waveform_selection_variable(*base)
                .map(|base| format!("{base}[...]")),
            NodeKind::Port { .. }
            | NodeKind::Net { .. }
            | NodeKind::Var { .. }
            | NodeKind::Array { .. }
            | NodeKind::FuncArg { .. }
            | NodeKind::NamedEvent => Some(self.assertion_selector_name(node)),
            _ => None,
        }
    }

    fn waveform_array_target(&self, node: NodeId) -> Option<NodeId> {
        match self.kind(node) {
            NodeKind::Array { .. } => Some(node),
            NodeKind::Expr(ExprKind::Ref { target }) => {
                target.and_then(|target| self.waveform_array_target(target))
            }
            NodeKind::Expr(ExprKind::HierPath { refs, .. }) => refs
                .iter()
                .rev()
                .flatten()
                .copied()
                .find_map(|target| self.waveform_array_target(target)),
            _ => None,
        }
    }
}
