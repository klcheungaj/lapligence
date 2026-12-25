//! Packed selects of resizable-container elements.

use super::collection::{CallWriteback, Select, TargetSelectors};
use super::*;
use crate::sim::codegen::lowering::expressions::after_statements;

/// Lowered element address: integral indices, or one string key.
#[derive(Clone)]
pub(in super::super) enum ElementKeys {
    Integral(Vec<IrExpr>),
    String(IrStringExpr),
}

/// A bit, part or indexed part-select rooted in one packed element of a
/// dynamic array, queue or associative array.
struct ContainerElementSelect {
    container: usize,
    /// Container indices that name the element, outermost first. A
    /// string-keyed associative array has exactly one string key.
    indices: Vec<NodeId>,
    /// Packed selects from the element outward. Each records the node whose
    /// packed type it selects, so intermediate bounds are retained.
    selects: Vec<(NodeId, Select)>,
    element: IrContainerElement,
}

/// A selected container element staged in a lexical copy.
/// A staged file-input destination selecting bits of a container element:
/// `prelude` freezes the keys and copies the element, the input writes
/// `target` (`width` bits of the copy), and `store` publishes the copy.
pub(in super::super) struct ContainerSelectInput {
    pub(in super::super) prelude: Vec<IrStmt>,
    pub(in super::super) target: IrLhs,
    pub(in super::super) width: u32,
    pub(in super::super) store: IrStmt,
}

struct ContainerSelectStage {
    /// Frozen key declarations, run first.
    keys: Vec<IrStmt>,
    /// Declaration of the element copy, initialized from the element.
    element: IrStmt,
    target: IrLhs,
    width: u32,
    store: IrStmt,
}

impl Codegen<'_> {
    /// Number of container indices that reach a non-container element.
    pub(super) fn container_index_depth(&self, container: usize) -> usize {
        let mut depth = 1;
        let mut element = &self.model.containers[container].element;
        while let IrContainerElement::Container { element: next, .. } = element {
            depth += 1;
            element = next;
        }
        depth
    }

    /// Resolve a packed select of a packed container element, or `None` when
    /// `node` is not one (including a whole-element access).
    fn container_element_select(&self, node: NodeId) -> Option<ContainerElementSelect> {
        let mut current = node;
        let mut outer = Vec::new();
        let (container, indices) = loop {
            let element = self.container_element_path(current).or_else(|| {
                self.associative_string_element(current)
                    .map(|(container, key)| (container, vec![key]))
            });
            if let Some((container, indices)) = element {
                if outer.is_empty() {
                    return None;
                }
                break (container, indices);
            }
            match self.kind(current) {
                NodeKind::Expr(ExprKind::ArraySelect { base, indices }) => {
                    // A select flattened across a bound element below the
                    // base (`afq[k][1][i][b]`, `afq[k][1]` bound).
                    if !self.staged_nested_elements.is_empty()
                        || !self.staged_element_members.is_empty()
                    {
                        if let Some((staged, covered)) = self.staged_select_below(current) {
                            let depth = covered + self.container_index_depth(staged);
                            if indices.len() > depth && depth > covered {
                                outer.push((*base, Select::Elements(indices[depth..].to_vec())));
                                break (staged, indices[covered..depth].to_vec());
                            }
                        }
                    }
                    if let Some(container) = self.container_of_select(current, *base) {
                        // A select flattened across the element boundary:
                        // `d[i][b]` arrives as one select with indices beyond
                        // the container depth.
                        // Fewer indices than a multidimensional fixed view
                        // has dimensions select a row (`fixed_view_slice`).
                        if let Some(dimensions) =
                            self.fixed_view_dims.get(&container.ir).map(Vec::len)
                        {
                            // Below an element of the view, whose select of
                            // every dimension is its one logical index.
                            let depth = dimensions + self.container_index_depth(container.ir) - 1;
                            if indices.len() <= depth {
                                return None;
                            }
                            let element =
                                self.view_element_select(current, container.ir, dimensions)?;
                            outer.push((*base, Select::Elements(indices[depth..].to_vec())));
                            let mut path = vec![element];
                            path.extend_from_slice(&indices[dimensions..depth]);
                            break (container.ir, path);
                        }
                        let depth = self.container_index_depth(container.ir);
                        if indices.len() <= depth {
                            return None;
                        }
                        outer.push((*base, Select::Elements(indices[depth..].to_vec())));
                        break (container.ir, indices[..depth].to_vec());
                    }
                    outer.push((*base, Select::Elements(indices.clone())));
                    current = *base;
                }
                NodeKind::Expr(ExprKind::BitSelect { base, index }) => {
                    outer.push((*base, Select::Elements(vec![*index])));
                    current = *base;
                }
                NodeKind::Expr(ExprKind::PartSelect { base, left, right }) => {
                    outer.push((*base, Select::Part(*left, *right)));
                    current = *base;
                }
                NodeKind::Expr(ExprKind::IndexedPartSelect {
                    base,
                    base_expr,
                    width_expr,
                    neg,
                }) => {
                    outer.push((*base, Select::Indexed(*base_expr, *width_expr, *neg)));
                    current = *base;
                }
                _ => return None,
            }
        };
        let element = self.container_element_type(container, indices.len())?;
        if !element.is_packed() {
            return None;
        }
        outer.reverse();
        Some(ContainerElementSelect {
            container,
            indices,
            selects: outer,
            element,
        })
    }

    fn is_string_keyed(&self, container: usize) -> bool {
        matches!(
            self.model.containers[container].kind,
            IrContainerKind::Associative {
                key: IrAssocKey::String
            }
        )
    }

    fn lower_element_keys(
        &mut self,
        path: &str,
        container: usize,
        indices: Vec<NodeId>,
    ) -> Result<ElementKeys, String> {
        if self.is_string_keyed(container) {
            let [key] = indices[..] else {
                return Err(format!(
                    "string-keyed associative element in `{path}` takes one key"
                ));
            };
            return Ok(ElementKeys::String(self.lower_string(path, key)?));
        }
        Ok(ElementKeys::Integral(
            self.lower_container_path_indices(path, container, indices)?,
        ))
    }

    fn container_element_read(
        container: usize,
        element: &IrContainerElement,
        keys: ElementKeys,
    ) -> IrExpr {
        let operation = match keys {
            ElementKeys::String(key) => IrContainerExpr::GetString { container, key },
            ElementKeys::Integral(indices) => match <[IrExpr; 1]>::try_from(indices) {
                Ok([index]) => IrContainerExpr::Get {
                    container,
                    index: Box::new(index),
                },
                Err(indices) => IrContainerExpr::GetNested { container, indices },
            },
        };
        IrExpr::new(
            IrExprKind::Container(Box::new(operation)),
            element.width(),
            element.signed(),
            None,
        )
    }

    fn container_select_steps(
        &mut self,
        path: &str,
        select: ContainerElementSelect,
    ) -> Result<Vec<crate::sim::ir::IrPackedSelect>, String> {
        let mut width = select.element.width();
        let mut steps = Vec::new();
        for (base, packed) in select.selects {
            self.packed_selection_steps(path, base, packed, &mut width, &mut steps)?;
        }
        Ok(steps)
    }

    /// Read a select flattened into one container select (`a[k][3]`). Selects
    /// written around a whole-element select are read by the generic packed
    /// select lowering over the element value.
    pub(super) fn lower_container_flattened_select(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<IrExpr>, String> {
        if !matches!(
            self.kind(node),
            NodeKind::Expr(ExprKind::ArraySelect { .. })
        ) {
            return Ok(None);
        }
        let Some(select) = self.container_element_select(node) else {
            return Ok(None);
        };
        let keys = self.lower_element_keys(path, select.container, select.indices.clone())?;
        let mut value = Self::container_element_read(select.container, &select.element, keys);
        for step in self.container_select_steps(path, select)? {
            value = super::collection::packed_formals::packed_step_read(value, step);
        }
        Ok(Some(value))
    }

    /// Freeze the keys of a selected container element and stage the element
    /// in a lexical copy: `target` selects into the copy and `store` writes
    /// the whole copy back through the ordinary element store. `tag` makes
    /// the locals unique at the site.
    fn container_select_stage(
        &mut self,
        path: &str,
        select: ContainerElementSelect,
        tag: &str,
    ) -> Result<ContainerSelectStage, String> {
        let container = select.container;
        let element = select.element.clone();
        let mut block = Vec::new();
        let keys = match self.lower_element_keys(path, container, select.indices.clone())? {
            ElementKeys::Integral(indices) => ElementKeys::Integral(
                indices
                    .into_iter()
                    .enumerate()
                    .map(|(position, index)| {
                        let name = format!("_csi{tag}_{position}");
                        let read = IrExpr::new(
                            IrExprKind::LocalRead(name.clone()),
                            index.width,
                            index.signed,
                            None,
                        );
                        block.push(IrStmt::DeclLocal {
                            name,
                            width: index.width,
                            signed: index.signed,
                            two_state: false,
                            init: Some(Box::new(index)),
                        });
                        read
                    })
                    .collect(),
            ),
            ElementKeys::String(key) => {
                let name = format!("_csk{tag}");
                block.push(IrStmt::DeclString {
                    name: name.clone(),
                    init: Some(key),
                });
                ElementKeys::String(IrStringExpr::LocalRead(name))
            }
        };
        let steps = self.container_select_steps(path, select)?;
        let element_name = format!("_cse{tag}");
        let target = IrLhs::PackedSelect {
            target: Box::new(IrLhs::WholeRef {
                addr: format!("&{element_name}"),
                width: element.width(),
                signed: element.signed(),
                two_state: false,
                shortreal: false,
            }),
            steps,
            signed: false,
            two_state: false,
        };
        let width = packed_lhs_width(&self.model, &target)
            .ok_or_else(|| format!("container element select in `{path}` has no width"))?;
        let element_decl = IrStmt::DeclLocal {
            name: element_name.clone(),
            width: element.width(),
            signed: element.signed(),
            two_state: false,
            init: Some(Box::new(Self::container_element_read(
                container,
                &element,
                keys.clone(),
            ))),
        };
        let value = IrExpr::new(
            IrExprKind::LocalRead(element_name),
            element.width(),
            element.signed(),
            None,
        );
        let store = IrStmt::Container(match keys {
            ElementKeys::String(key) => Box::new(IrContainerStmt::SetString {
                container,
                key,
                value,
            }),
            ElementKeys::Integral(indices) => match <[IrExpr; 1]>::try_from(indices) {
                Ok([index]) => Box::new(IrContainerStmt::Set {
                    container,
                    index,
                    value,
                }),
                Err(indices) => Box::new(IrContainerStmt::SetNested {
                    container,
                    indices,
                    value,
                }),
            },
        });
        Ok(ContainerSelectStage {
            keys: block,
            element: element_decl,
            target,
            width,
            store,
        })
    }

    /// A file-input destination selecting bits of a packed container element
    /// (`d[i][3:0]`, SIM-026): the prelude freezes the keys and copies the
    /// element, the input writes the selected bits of the copy, and `store`
    /// publishes the copy. `None` when `node` is not such a select.
    pub(in super::super) fn container_select_input_stage(
        &mut self,
        path: &str,
        node: NodeId,
        tag: &str,
    ) -> Result<Option<ContainerSelectInput>, String> {
        let Some(select) = self.container_element_select(node) else {
            return Ok(None);
        };
        let stage = self.container_select_stage(path, select, tag)?;
        let mut prelude = stage.keys;
        prelude.push(stage.element);
        Ok(Some(ContainerSelectInput {
            prelude,
            target: stage.target,
            width: stage.width,
            store: stage.store,
        }))
    }

    /// The copy-out destination of an output or inout actual naming one
    /// whole packed or real element of a resizable container (SV 13.5): the
    /// formal's final value is stored there after the callee returns. With
    /// `TargetSelectors::AtCall` the element's keys are evaluated once into
    /// locals before the call; with `AtCopyOut` the store evaluates them (and
    /// an inout's read evaluates them again at the call). An element below
    /// an array nested in a container element binds the levels it crosses
    /// at the store and at the read ([`Self::copied_out_nested_element`]).
    pub(in super::super) fn container_element_writeback(
        &mut self,
        path: &str,
        actual: NodeId,
        tag: &str,
        read_actual: bool,
        selectors: TargetSelectors,
    ) -> Result<Option<(CallWriteback, Option<IrExpr>)>, String> {
        if selectors == TargetSelectors::AtCopyOut && self.copied_out_nested_element(actual) {
            return self
                .nested_element_writeback(path, actual, read_actual)
                .map(Some);
        }
        let Some((container, indices)) = self.container_element_path(actual).or_else(|| {
            self.associative_string_element(actual)
                .map(|(container, key)| (container, vec![key]))
        }) else {
            return Ok(None);
        };
        if indices.len() != 1 {
            return Ok(None);
        }
        let element = self.model.containers[container].element.clone();
        if !matches!(
            element,
            IrContainerElement::Packed { .. } | IrContainerElement::Real { .. }
        ) {
            return Ok(None);
        }
        let mut prelude = Vec::new();
        let keys = match self.lower_element_keys(path, container, indices)? {
            keys if selectors == TargetSelectors::AtCopyOut => keys,
            ElementKeys::Integral(indices) => ElementKeys::Integral(
                indices
                    .into_iter()
                    .enumerate()
                    .map(|(position, index)| {
                        let name = format!("_call_key_{tag}_{position}");
                        let read = IrExpr::new(
                            IrExprKind::LocalRead(name.clone()),
                            index.width,
                            index.signed,
                            None,
                        );
                        prelude.push(IrStmt::DeclLocal {
                            name,
                            width: index.width,
                            signed: index.signed,
                            two_state: false,
                            init: Some(Box::new(index)),
                        });
                        read
                    })
                    .collect(),
            ),
            ElementKeys::String(key) => {
                let name = format!("_call_key_{tag}");
                prelude.push(IrStmt::DeclString {
                    name: name.clone(),
                    init: Some(key),
                });
                ElementKeys::String(IrStringExpr::LocalRead(name))
            }
        };
        // An element through a computed handle is located where an inout's
        // read takes it and again at the copy-out (decision VM-D1).
        let rebind = self
            .take_placed_interface_bindings(actual)
            .unwrap_or_default();
        let read = read_actual.then(|| Self::element_copy_read(container, &element, keys.clone()));
        let read = match read {
            Some(read) if !rebind.is_empty() => Some(after_statements(rebind.clone(), read)),
            read => read,
        };
        Ok(Some((
            CallWriteback::Container {
                container,
                keys,
                element,
                prelude,
                rebind,
                publish: Vec::new(),
            },
            read,
        )))
    }

    /// [`Self::container_element_writeback`] of an element below an array
    /// nested in a container element: an inout's read binds the levels it
    /// crosses where it copies in, and the store binds them again, as an
    /// assignment target, where it copies out (SV 13.5.2, decision EO-D3).
    fn nested_element_writeback(
        &mut self,
        path: &str,
        actual: NodeId,
        read_actual: bool,
    ) -> Result<(CallWriteback, Option<IrExpr>), String> {
        let read = match read_actual {
            true => {
                let staged = self.stage_copied_element(path, actual, false)?;
                let located = self.nested_element_location(path, actual);
                let bindings = staged.map(|(mut before, mut after)| {
                    self.end_element_member_staging();
                    before.append(&mut after);
                    before
                });
                let (container, keys, element) = located?;
                let read = Self::element_copy_read(container, &element, keys);
                Some(match bindings {
                    Some(bindings) => after_statements(bindings, read),
                    None => read,
                })
            }
            false => None,
        };
        let staged = self.stage_copied_element(path, actual, true)?;
        let located = self.nested_element_location(path, actual);
        let (rebind, publish) = match staged {
            Some(staged) => {
                self.end_element_member_staging();
                staged
            }
            None => Default::default(),
        };
        let (container, keys, element) = located?;
        Ok((
            CallWriteback::Container {
                container,
                keys,
                element,
                prelude: Vec::new(),
                rebind,
                publish,
            },
            read,
        ))
    }

    /// The container, keys and element type of the packed or real element
    /// `actual` names below the nested levels bound for it.
    fn nested_element_location(
        &mut self,
        path: &str,
        actual: NodeId,
    ) -> Result<(usize, ElementKeys, IrContainerElement), String> {
        let unsupported = || {
            format!(
                "output or inout actual `{}` in `{path}` does not select a packed or real element of a nested array",
                self.message_text(actual, "this actual")
            )
        };
        let (container, indices) = self
            .container_element_path(actual)
            .or_else(|| {
                self.associative_string_element(actual)
                    .map(|(container, key)| (container, vec![key]))
            })
            .ok_or_else(unsupported)?;
        let element = self
            .container_element_type(container, indices.len())
            .filter(|element| {
                matches!(
                    element,
                    IrContainerElement::Packed { .. } | IrContainerElement::Real { .. }
                )
            })
            .ok_or_else(unsupported)?;
        let keys = self.lower_element_keys(path, container, indices)?;
        Ok((container, keys, element))
    }

    /// The read of a packed or real element at `keys` an inout copies in.
    fn element_copy_read(
        container: usize,
        element: &IrContainerElement,
        keys: ElementKeys,
    ) -> IrExpr {
        let real = matches!(element, IrContainerElement::Real { .. });
        let operation = match keys {
            ElementKeys::String(key) => match real {
                true => IrContainerExpr::GetStringReal { container, key },
                false => IrContainerExpr::GetString { container, key },
            },
            ElementKeys::Integral(indices) => match (<[IrExpr; 1]>::try_from(indices), real) {
                (Ok([index]), false) => IrContainerExpr::Get {
                    container,
                    index: Box::new(index),
                },
                (Ok([index]), true) => IrContainerExpr::GetReal {
                    container,
                    index: Box::new(index),
                },
                (Err(indices), false) => IrContainerExpr::GetNested { container, indices },
                (Err(indices), true) => IrContainerExpr::GetNestedReal { container, indices },
            },
        };
        IrExpr::new(
            IrExprKind::Container(Box::new(operation)),
            element.width(),
            element.signed(),
            None,
        )
    }

    /// Lower `c[i][sel] = rhs` as one read/modify/write of the element. Indices and
    /// the right-hand side are evaluated once before the read, so a function that
    /// updates the element is not overwritten by a stale copy. The write-back uses the
    /// whole-element store: invalid indices are ignored, `q[$+1]` appends, and a missing
    /// associative key is created from the array's default before the bits are replaced.
    pub(super) fn lower_container_select_assignment(
        &mut self,
        path: &str,
        lhs: NodeId,
        rhs: NodeId,
        blocking: bool,
        op: Operation,
    ) -> Result<Option<IrStmt>, String> {
        let Some(select) = self.container_element_select(lhs) else {
            return Ok(None);
        };
        if !blocking {
            return Err(format!(
                "nonblocking assignment to resizable container element in `{path}` is illegal"
            ));
        }
        if op != Operation::Assignment {
            return Err(format!(
                "compound assignment to resizable container element in `{path}` is not supported"
            ));
        }
        let stage = self.container_select_stage(path, select, &lhs.0.to_string())?;
        let mut block = stage.keys;
        let value = self.lower_expr(path, rhs)?;
        let value = apply_lhs_assignment_context(&self.model, &stage.target, value);
        let value = ir_to_storage(value, stage.width, false, false)?;
        let value_name = format!("_csv{}", lhs.0);
        block.push(IrStmt::DeclLocal {
            name: value_name.clone(),
            width: stage.width,
            signed: false,
            two_state: false,
            init: Some(Box::new(value)),
        });
        block.push(stage.element);
        block.push(IrStmt::Assign {
            lhs: stage.target,
            rhs: IrExpr::new(IrExprKind::LocalRead(value_name), stage.width, false, None),
            nba: false,
        });
        block.push(stage.store);
        Ok(Some(IrStmt::Block(block)))
    }

    /// A blocking assignment with intra-assignment timing whose destination
    /// selects bits of one packed resizable-container element
    /// (`q[i][3:0] = @e v`). The value is captured before `wait`; the keys,
    /// the element copy, the select write and the store all run after it,
    /// so the destination is resolved when the control completes (SV 9.4.5,
    /// 10.4.1) and the element's other bits are the ones it has then.
    /// `None` when `lhs` is not such a select.
    pub(in super::super) fn lower_container_select_timed_assignment(
        &mut self,
        path: &str,
        lhs: NodeId,
        rhs: NodeId,
        wait: &[IrStmt],
    ) -> Result<Option<IrStmt>, String> {
        let Some(select) = self.container_element_select(lhs) else {
            return Ok(None);
        };
        let stage = self.container_select_stage(path, select, &lhs.0.to_string())?;
        let value = self.lower_expr(path, rhs)?;
        let value = apply_lhs_assignment_context(&self.model, &stage.target, value);
        let value = ir_to_storage(value, stage.width, false, false)?;
        let value_name = format!("_csv{}", lhs.0);
        let mut block = vec![IrStmt::DeclLocal {
            name: value_name.clone(),
            width: stage.width,
            signed: false,
            two_state: false,
            init: Some(Box::new(value)),
        }];
        block.extend(wait.iter().cloned());
        block.extend(stage.keys);
        block.push(stage.element);
        block.push(IrStmt::Assign {
            lhs: stage.target,
            rhs: IrExpr::new(IrExprKind::LocalRead(value_name), stage.width, false, None),
            nba: false,
        });
        block.push(stage.store);
        Ok(Some(IrStmt::Block(block)))
    }
}
