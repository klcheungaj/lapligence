//! Container calls consume only explicitly prepared operand snapshots.
use super::*;
/// The item a path names below `_llg_element`, a value of type `ty`, for a
/// write.
fn element_item(ty: &IrContainerElement, path: &[u32]) -> Result<String, String> {
    super::super::native_values::item_path("_llg_element", ty, path, true)
}

/// Element `index` of the fixed-array item `item` (an `llg_value_t*`) of
/// `total` elements: dense items, or a cell stored on use that only a
/// `write` creates.
fn fixed_item_element(item: &str, total: u64, index: &str, write: bool) -> String {
    if crate::sim::ir::fixed_cells_count(total) {
        let locator = if write {
            "llg_value_cells_at"
        } else {
            "llg_value_cells_read"
        };
        format!("(*{locator}({item}, {index}))")
    } else {
        format!("({item})->value.items[{index}]")
    }
}

/// Whether a nested queue element is built from an associative array.
fn assoc_source(ctx: &RCtx<'_>, source: usize) -> bool {
    matches!(
        ctx.model.containers[source].kind,
        IrContainerKind::Associative { .. }
    )
}

pub(super) fn render(
    frame: &mut Frame<'_, '_>,
    operation: &IrContainerStmt,
    owners: &mut Vec<Value>,
    strings: &mut Vec<NativeValue>,
) -> Result<String, String> {
    let ctx = frame.ctx;
    Ok(match operation {
        IrContainerStmt::Declare(_)
        | IrContainerStmt::SharedDeclare(_)
        | IrContainerStmt::BindElement { .. }
        | IrContainerStmt::TouchValue { .. }
        | IrContainerStmt::NbaBindOpen
        | IrContainerStmt::NbaBindClose
        | IrContainerStmt::NbaHoldOpen(_)
        | IrContainerStmt::NbaHoldClose
        | IrContainerStmt::NbaLocate { .. }
        | IrContainerStmt::NbaLocateEnd => {
            return Err(
                "container declarations and update brackets are emitted by the frame".into(),
            )
        }
        IrContainerStmt::TouchContents(container) => {
            let storage = &ctx.model.containers[*container];
            let touch = match storage.kind {
                IrContainerKind::Dynamic => "llg_dyn_value_touch",
                IrContainerKind::Queue { .. } => "llg_queue_value_touch",
                IrContainerKind::Associative { .. } => "llg_assoc_value_touch",
            };
            format!("    {touch}(&{});\n", name(frame, *container)?)
        }
        IrContainerStmt::StreamAssign {
            container,
            source,
            slice,
            direction,
            selector,
        } => {
            let source = operand(frame, owners, source)?;
            let (selector_kind, first, second) = stream_selector(frame, owners, selector.as_ref())?;
            let function = match ctx.model.containers[*container].kind {
                IrContainerKind::Dynamic => "llg_dyn_unstream_assign",
                IrContainerKind::Queue { .. } => "llg_queue_unstream_assign",
                IrContainerKind::Associative { .. } => {
                    return Err("associative arrays are not legal streaming targets".into())
                }
            };
            format!(
                "    {function}(&{}, {}, {slice}, {}, {selector_kind}, {first}, {second});\n",
                name(frame, *container)?,
                source.code,
                matches!(direction, IrStreamDirection::RightToLeft) as u8
            )
        }
        IrContainerStmt::BitStreamAssign {
            container,
            stream,
            exact,
        } => {
            let function = match ctx.model.containers[*container].kind {
                IrContainerKind::Dynamic => "llg_bitstream_to_dyn",
                IrContainerKind::Queue { .. } => "llg_bitstream_to_queue",
                IrContainerKind::Associative { .. } => {
                    return Err("associative arrays are not legal bit-stream destinations".into())
                }
            };
            let bits = frame.bit_stream(stream, owners, strings)?;
            format!(
                "    {function}(&{}, &{bits}, {});\n    llg_bitstream_destroy(&{bits});\n",
                name(frame, *container)?,
                u8::from(*exact)
            )
        }
        IrContainerStmt::DynamicNew {
            container,
            size,
            initializer,
        } => {
            let generic = !ctx.model.containers[*container].element.is_packed();
            let function = if generic {
                "llg_dyn_value_new"
            } else {
                "llg_dyn_new"
            };
            format!(
                "    {function}(&{}, {}, {});\n",
                name(frame, *container)?,
                operand(frame, owners, size)?.code,
                initializer
                    .map(|index| name(frame, index).map(|name| format!("&{name}")))
                    .transpose()?
                    .unwrap_or_else(|| "NULL".to_owned())
            )
        }
        IrContainerStmt::CopyRange {
            dst,
            dst_start,
            src,
            src_start,
            count,
        } => {
            // Rows of a multidimensional class property hold packed cells.
            let function = if ctx.model.containers[*dst].element.is_packed() {
                "llg_dyn_copy_range"
            } else {
                "llg_dyn_value_copy_range"
            };
            format!(
                "    {function}(&{}, {}, &{}, {}, {count}ULL);\n",
                name(frame, *dst)?,
                operand(frame, owners, dst_start)?.code,
                name(frame, *src)?,
                operand(frame, owners, src_start)?.code
            )
        }
        IrContainerStmt::Nonblocking {
            target,
            dst_start,
            src,
            src_start,
            count,
            delay,
        } => {
            let dst_start = match dst_start {
                Some(start) => operand(frame, owners, start)?.code,
                None => zero_operand(frame, owners),
            };
            let whole = u8::from(dst_start_whole(operation));
            let (target, src, src_start) = (
                name(frame, *target)?,
                name(frame, *src)?,
                operand(frame, owners, src_start)?.code,
            );
            match delay {
                None => format!(
                    "    llg_dyn_value_nba(&{target}, {dst_start}, &{src}, {src_start}, {count}ULL, {whole});\n"
                ),
                Some(delay) => {
                    let ticks = frame.delay(delay)?;
                    format!(
                        "    llg_dyn_value_nba_after(&{target}, {dst_start}, &{src}, {src_start}, {count}ULL, {whole}, {ticks});\n"
                    )
                }
            }
        }
        IrContainerStmt::Merge { dst, left, right } => format!(
            "    {}(&{}, &{}, &{});\n",
            {
                let container = &ctx.model.containers[*dst];
                match (&container.kind, container.element.is_packed()) {
                    (IrContainerKind::Dynamic, true) => "llg_dyn_merge",
                    (IrContainerKind::Dynamic, false) => "llg_dyn_value_merge",
                    (IrContainerKind::Queue { .. }, true) => "llg_queue_merge",
                    (IrContainerKind::Queue { .. }, false) => "llg_queue_value_merge",
                    (IrContainerKind::Associative { .. }, true) => "llg_assoc_merge",
                    (IrContainerKind::Associative { .. }, false) => "llg_assoc_value_merge",
                }
            },
            name(frame, *dst)?,
            name(frame, *left)?,
            name(frame, *right)?
        ),
        IrContainerStmt::Copy { dst, src }
            if matches!(
                (
                    &ctx.model.containers[*dst].kind,
                    &ctx.model.containers[*src].kind
                ),
                (IrContainerKind::Dynamic, IrContainerKind::Queue { .. })
                    | (IrContainerKind::Queue { .. }, IrContainerKind::Dynamic)
            ) =>
        {
            // Dynamic array <-> queue (SV 7.6): packed storage assigns the
            // source's element array; recursive storage copies a view.
            let to_dynamic = matches!(ctx.model.containers[*dst].kind, IrContainerKind::Dynamic);
            let source = name(frame, *src)?;
            if ctx.model.containers[*dst].element.is_packed()
                && ctx.model.containers[*src].initial_size.is_some()
            {
                // A fixed array may store its elements on use.
                format!(
                    "    {{ sv4_t* _llg_scratch; const sv4_t* _llg_data = llg_dyn_borrow_all(&{source}, &_llg_scratch); llg_queue_assign_values(&{}, _llg_data, {source}.size); free(_llg_scratch); }}\n",
                    name(frame, *dst)?
                )
            } else if ctx.model.containers[*dst].element.is_packed() {
                format!(
                    "    {}(&{}, {source}.data, {source}.size);\n",
                    if to_dynamic {
                        "llg_dyn_assign_values"
                    } else {
                        "llg_queue_assign_values"
                    },
                    name(frame, *dst)?
                )
            } else {
                format!(
                    "    {}(&{}, &{source});\n",
                    if to_dynamic {
                        "llg_dyn_value_copy_from_queue"
                    } else {
                        "llg_queue_value_copy_from_dyn"
                    },
                    name(frame, *dst)?
                )
            }
        }
        IrContainerStmt::Copy { dst, src } => {
            let generic = !ctx.model.containers[*dst].element.is_packed();
            let function = if generic {
                match ctx.model.containers[*dst].kind {
                    IrContainerKind::Dynamic => "llg_dyn_value_copy",
                    IrContainerKind::Queue { .. } => "llg_queue_value_copy",
                    IrContainerKind::Associative { .. } => "llg_assoc_value_copy",
                }
            } else {
                match ctx.model.containers[*dst].kind {
                    IrContainerKind::Dynamic => "llg_dyn_copy",
                    IrContainerKind::Queue { .. } => "llg_queue_copy",
                    IrContainerKind::Associative { .. } => "llg_assoc_copy",
                }
            };
            format!(
                "    {function}(&{}, &{});\n",
                name(frame, *dst)?,
                name(frame, *src)?
            )
        }
        IrContainerStmt::MethodAssign {
            dst,
            src,
            method,
            callback,
        } if ctx.model.containers[*src].element.is_real() => {
            let function = if ctx.model.containers[*dst].element.is_packed() {
                "llg_real_method_assign_indices"
            } else {
                "llg_real_method_assign_values"
            };
            let source = name(frame, *src)?;
            if ctx.model.containers[*src].initial_size.is_some() {
                // A fixed array may store its elements on use.
                return Ok(format!(
                    "    {{ llg_value_t* _llg_scratch; const llg_value_t* _llg_data = llg_dyn_value_borrow_all(&{source}, &_llg_scratch); {function}(&{}, _llg_data, {source}.size, {}, {}, NULL); free(_llg_scratch); }}\n",
                    name(frame, *dst)?,
                    method_code(*method),
                    callback.as_deref().unwrap_or("NULL")
                ));
            }
            format!(
                "    {function}(&{}, {source}.data, {source}.size, {}, {}, NULL);\n",
                name(frame, *dst)?,
                method_code(*method),
                callback.as_deref().unwrap_or("NULL")
            )
        }
        IrContainerStmt::MethodAssign {
            dst,
            src,
            method,
            callback,
        } => {
            let function = match ctx.model.containers[*src].kind {
                IrContainerKind::Dynamic => "llg_dyn_method_assign",
                IrContainerKind::Queue { .. } => "llg_queue_method_assign",
                IrContainerKind::Associative { .. } => "llg_assoc_method_assign",
            };
            format!(
                "    {function}(&{}, &{}, {}, {}, NULL);\n",
                name(frame, *dst)?,
                name(frame, *src)?,
                method_code(*method),
                callback.as_deref().unwrap_or("NULL")
            )
        }
        IrContainerStmt::Gather {
            dst,
            src,
            positions,
            keys,
        } => {
            let source = &ctx.model.containers[*src];
            let generic = !source.element.is_packed();
            let string_keys = matches!(
                source.kind,
                IrContainerKind::Associative {
                    key: IrAssocKey::String
                }
            );
            let (function, keys_argument) = match (&source.kind, *keys, generic) {
                (IrContainerKind::Associative { .. }, true, _) if string_keys => (
                    if generic {
                        "llg_assoc_value_gather_string_keys"
                    } else {
                        "llg_assoc_gather_string_keys"
                    },
                    None,
                ),
                (IrContainerKind::Associative { .. }, true, true) => {
                    ("llg_assoc_value_gather_keys", None)
                }
                (IrContainerKind::Associative { .. }, keys, false) => {
                    ("llg_assoc_gather", Some(keys))
                }
                (IrContainerKind::Associative { .. }, false, true) => {
                    ("llg_assoc_value_gather", None)
                }
                // Indices of a dynamic array or queue are the positions.
                (IrContainerKind::Dynamic | IrContainerKind::Queue { .. }, true, _) => {
                    let size = match (&source.kind, generic) {
                        (IrContainerKind::Dynamic, false) => "llg_dyn_size",
                        (IrContainerKind::Dynamic, true) => "llg_dyn_value_size",
                        (_, false) => "llg_queue_size",
                        (_, true) => "llg_queue_value_size",
                    };
                    return Ok(format!(
                        "    llg_method_gather_positions(&{}, &{}, {size}(&{}));\n",
                        name(frame, *dst)?,
                        name(frame, *positions)?,
                        name(frame, *src)?
                    ));
                }
                (IrContainerKind::Dynamic, false, false) => ("llg_dyn_gather", Some(false)),
                (IrContainerKind::Queue { .. }, false, false) => ("llg_queue_gather", Some(false)),
                (IrContainerKind::Dynamic, false, true) => ("llg_dyn_value_gather", None),
                (IrContainerKind::Queue { .. }, false, true) => ("llg_queue_value_gather", None),
            };
            let source_name = name(frame, *src)?;
            format!(
                "    {function}(&{}, &{source_name}, &{}{});\n",
                name(frame, *dst)?,
                name(frame, *positions)?,
                keys_argument
                    .map(|keys| format!(", {}", u8::from(keys)))
                    .unwrap_or_default()
            )
        }
        IrContainerStmt::UniquePositions { positions, keys } => {
            let function = if ctx.model.containers[*keys].element.is_packed() {
                "llg_method_unique_positions"
            } else {
                "llg_method_unique_value_positions"
            };
            format!(
                "    {function}(&{}, &{});\n",
                name(frame, *positions)?,
                name(frame, *keys)?
            )
        }
        IrContainerStmt::SortByKeys {
            container,
            keys,
            descending,
        } => {
            let target = &ctx.model.containers[*container];
            let function = match (&target.kind, target.element.is_packed()) {
                (IrContainerKind::Dynamic, true) => "llg_dyn_sort_by_keys",
                (IrContainerKind::Queue { .. }, true) => "llg_queue_sort_by_keys",
                (IrContainerKind::Dynamic, false) => "llg_dyn_value_sort_by_keys",
                (IrContainerKind::Queue { .. }, false) => "llg_queue_value_sort_by_keys",
                (IrContainerKind::Associative { .. }, _) => {
                    return Err("keyed ordering cannot target an associative array".into())
                }
            };
            let keys_name = name(frame, *keys)?;
            let (packed, value) = if ctx.model.containers[*keys].element.is_packed() {
                (format!("&{keys_name}"), "NULL".to_owned())
            } else {
                ("NULL".to_owned(), format!("&{keys_name}"))
            };
            format!(
                "    {function}(&{}, {packed}, {value}, {});\n",
                name(frame, *container)?,
                u8::from(*descending)
            )
        }
        IrContainerStmt::Method {
            container,
            method,
            callback,
        } if !ctx.model.containers[*container].element.is_packed() => {
            // Real elements reorder numerically inside the value container.
            if callback.is_some() {
                return Err(
                    "keyed array methods over non-packed elements are not supported".into(),
                );
            }
            let function = match ctx.model.containers[*container].kind {
                IrContainerKind::Dynamic => "llg_dyn_value_method",
                IrContainerKind::Queue { .. } => "llg_queue_value_method",
                IrContainerKind::Associative { .. } => {
                    return Err("in-place array method cannot target an associative array".into())
                }
            };
            format!(
                "    {function}(&{}, {});\n",
                name(frame, *container)?,
                method_code(*method)
            )
        }
        IrContainerStmt::Method {
            container,
            method,
            callback,
        } => {
            let function = match ctx.model.containers[*container].kind {
                IrContainerKind::Dynamic => "llg_dyn_method",
                IrContainerKind::Queue { .. } => "llg_queue_method",
                IrContainerKind::Associative { .. } => {
                    return Err("in-place array method cannot target an associative array".into())
                }
            };
            format!(
                "    {function}(&{}, {}, {}, NULL);\n",
                name(frame, *container)?,
                method_code(*method),
                callback.as_deref().unwrap_or("NULL")
            )
        }
        IrContainerStmt::SetRange {
            container,
            start,
            values,
        } => {
            let start = operand(frame, owners, start)?.code;
            let values = values
                .iter()
                .map(|value| Ok(operand(frame, owners, value)?.code))
                .collect::<Result<Vec<_>, String>>()?;
            format!(
                "    llg_dyn_set_range(&{}, {start}, (const sv4_t[]){{ {} }}, {});\n",
                name(frame, *container)?,
                values.join(", "),
                values.len()
            )
        }
        IrContainerStmt::AssignValues { container, values } => {
            let data = if values.is_empty() {
                "NULL".to_owned()
            } else {
                let values = values
                    .iter()
                    .map(|value| Ok(operand(frame, owners, value)?.code))
                    .collect::<Result<Vec<_>, String>>()?
                    .join(", ");
                format!("(const sv4_t[]){{ {values} }}")
            };
            format!(
                "    {}_assign_values(&{}, {}, {});\n",
                prefix(&ctx.model.containers[*container].kind),
                name(frame, *container)?,
                data,
                values.len()
            )
        }
        IrContainerStmt::QueueAssign { container, sources } => {
            let generic = !ctx.model.containers[*container].element.is_packed();
            let source_count = sources.len();
            let sources = sources
                .iter()
                .map(|source| {
                    let (queue, left, right, left_unbounded, right_unbounded) = match source {
                        IrQueueSource::Whole(source) => (
                            name(frame, *source)?,
                            zero_operand(frame, owners),
                            zero_operand(frame, owners),
                            0,
                            1,
                        ),
                        IrQueueSource::Slice {
                            container: source,
                            left,
                            right,
                        } => {
                            let queue = name(frame, *source)?;
                            let mut render_bound = |bound: &IrQueueBound| match bound {
                                IrQueueBound::Value(value) => {
                                    operand(frame, owners, value).map(|value| value.code)
                                }
                                IrQueueBound::Unbounded => Ok(
                                    zero_operand(frame, owners),
                                ),
                            };
                            (
                                queue,
                                render_bound(left)?,
                                render_bound(right)?,
                                matches!(left, IrQueueBound::Unbounded) as u8,
                                matches!(right, IrQueueBound::Unbounded) as u8,
                            )
                        }
                    };
                    if generic {
                        Ok(format!(
                            "{{ .queue = NULL, .left = {left}, .right = {right}, .left_unbounded = {left_unbounded}, .right_unbounded = {right_unbounded}, .value_queue = &{queue}, .value_kind = 1 }}"
                        ))
                    } else {
                        Ok(format!(
                            "{{ &{queue}, {left}, {right}, {left_unbounded}, {right_unbounded} }}"
                        ))
                    }
                })
                .collect::<Result<Vec<_>, String>>()?
                .join(", ");
            let data = if sources.is_empty() {
                "NULL".to_owned()
            } else {
                format!("(const llg_queue_source_t[]){{ {sources} }}")
            };
            let function = if generic {
                "llg_queue_value_assign_sources"
            } else {
                "llg_queue_assign_sources"
            };
            format!(
                "    {function}(&{}, {}, {});\n",
                name(frame, *container)?,
                data,
                source_count
            )
        }
        IrContainerStmt::AssignRealValues { container, values } => {
            let data = if values.is_empty() {
                "NULL".to_owned()
            } else {
                let values = values
                    .iter()
                    .map(|value| {
                        let rendered = operand(frame, owners, value)?;
                        Ok(if rendered.width == 0 {
                            rendered.code
                        } else {
                            format!("sv4_to_real({})", rendered.code)
                        })
                    })
                    .collect::<Result<Vec<_>, String>>()?
                    .join(", ");
                format!("(const double[]){{ {values} }}")
            };
            let function = match ctx.model.containers[*container].kind {
                IrContainerKind::Dynamic => "llg_dyn_value_assign_reals",
                IrContainerKind::Queue { .. } => "llg_queue_value_assign_reals",
                IrContainerKind::Associative { .. } => {
                    return Err("real associative positional assignment is unsupported".into())
                }
            };
            format!(
                "    {function}(&{}, {}, {});\n",
                name(frame, *container)?,
                data,
                values.len()
            )
        }
        IrContainerStmt::AssignStringValues { container, values } => {
            let data = if values.is_empty() {
                "NULL".to_owned()
            } else {
                let values = values
                    .iter()
                    .map(|value| text_operand(frame, strings, value))
                    .collect::<Result<Vec<_>, String>>()?
                    .join(", ");
                format!("(llg_string_t[]){{ {values} }}")
            };
            let function = match ctx.model.containers[*container].kind {
                IrContainerKind::Dynamic => "llg_dyn_value_assign_strings",
                IrContainerKind::Queue { .. } => "llg_queue_value_assign_strings",
                IrContainerKind::Associative { .. } => {
                    return Err("string associative positional assignment is unsupported".into())
                }
            };
            format!(
                "    {function}(&{}, {}, {});\n",
                name(frame, *container)?,
                data,
                values.len()
            )
        }
        IrContainerStmt::AssignChandleValues { container, values } => {
            let data = if values.is_empty() {
                "NULL".to_owned()
            } else {
                let values = values
                    .iter()
                    .map(|value| frame.chandle(value))
                    .collect::<Result<Vec<_>, String>>()?
                    .join(", ");
                format!("(void *[]){{ {values} }}")
            };
            let function = match ctx.model.containers[*container].kind {
                IrContainerKind::Dynamic => "llg_dyn_value_assign_chandles",
                IrContainerKind::Queue { .. } => "llg_queue_value_assign_chandles",
                IrContainerKind::Associative { .. } => {
                    return Err("chandle associative positional assignment is unsupported".into())
                }
            };
            format!(
                "    {function}(&{}, {}, {});\n",
                name(frame, *container)?,
                data,
                values.len()
            )
        }
        IrContainerStmt::Delete(index) => {
            if ctx.model.containers[*index].element.is_packed() {
                format!(
                    "    {}_delete(&{});\n",
                    prefix(&ctx.model.containers[*index].kind),
                    name(frame, *index)?
                )
            } else {
                let function = match ctx.model.containers[*index].kind {
                    IrContainerKind::Dynamic => "llg_dyn_value_delete",
                    IrContainerKind::Queue { .. } => "llg_queue_value_delete",
                    IrContainerKind::Associative { .. } => "llg_assoc_value_delete",
                };
                format!("    {function}(&{});\n", name(frame, *index)?)
            }
        }
        IrContainerStmt::Set {
            container,
            index,
            value,
        } => {
            let method = match ctx.model.containers[*container].kind {
                IrContainerKind::Dynamic
                    if ctx.model.containers[*container].element.is_packed() =>
                {
                    "llg_dyn_set"
                }
                IrContainerKind::Queue { .. }
                    if ctx.model.containers[*container].element.is_packed() =>
                {
                    "llg_queue_set"
                }
                IrContainerKind::Associative {
                    key:
                        IrAssocKey::Integral { .. } | IrAssocKey::Wildcard | IrAssocKey::Handle { .. },
                } if ctx.model.containers[*container].element.is_packed() => {
                    "llg_assoc_set_integral"
                }
                IrContainerKind::Queue { .. } => "llg_queue_value_set",
                IrContainerKind::Associative {
                    key:
                        IrAssocKey::Integral { .. } | IrAssocKey::Wildcard | IrAssocKey::Handle { .. },
                } => "llg_assoc_value_set_integral",
                IrContainerKind::Dynamic => {
                    return Err(
                        "packed container write used with a non-packed dynamic element".into(),
                    )
                }
                IrContainerKind::Associative {
                    key: IrAssocKey::String,
                } => return Err("packed index used for string-keyed associative array".into()),
            };
            format!(
                "    (void){method}(&{}, {}, {});\n",
                name(frame, *container)?,
                operand(frame, owners, index)?.code,
                operand(frame, owners, value)?.code
            )
        }
        IrContainerStmt::SetReal {
            container,
            index,
            value,
        } => {
            let index_code = operand(frame, owners, index)?.code;
            let rendered = operand(frame, owners, value)?;
            let value = if rendered.width == 0 {
                rendered.code
            } else {
                format!("sv4_to_real({})", rendered.code)
            };
            let function = match ctx.model.containers[*container].kind {
                IrContainerKind::Dynamic => "llg_dyn_value_set_real",
                IrContainerKind::Queue { .. } => "llg_queue_value_set_real",
                IrContainerKind::Associative { .. } => "llg_assoc_value_set_integral_real",
            };
            format!(
                "    (void){function}(&{}, {}, {});\n",
                name(frame, *container)?,
                index_code,
                value
            )
        }
        IrContainerStmt::SetStringValue {
            container,
            index,
            value,
        } => {
            if let (IrContainerKind::Dynamic, Some(position)) =
                (&ctx.model.containers[*container].kind, dyn_position(index))
            {
                let owner = frame.string(value)?;
                let statement = format!(
                    "    (void)llg_dyn_value_move_string_at(&{}, {position}ULL, {});\n",
                    name(frame, *container)?,
                    owner.address
                );
                strings.push(owner);
                return Ok(statement);
            }
            let function = match ctx.model.containers[*container].kind {
                IrContainerKind::Dynamic => "llg_dyn_value_set_string",
                IrContainerKind::Queue { .. } => "llg_queue_value_set_string",
                IrContainerKind::Associative { .. } => "llg_assoc_value_set_integral_string",
            };
            format!(
                "    (void){function}(&{}, {}, {});\n",
                name(frame, *container)?,
                operand(frame, owners, index)?.code,
                text_operand(frame, strings, value)?
            )
        }
        IrContainerStmt::SetChandleValue {
            container,
            index,
            value,
        } => {
            if let (IrContainerKind::Dynamic, Some(position)) =
                (&ctx.model.containers[*container].kind, dyn_position(index))
            {
                return Ok(format!(
                    "    (void)llg_dyn_value_set_chandle_at(&{}, {position}ULL, {});\n",
                    name(frame, *container)?,
                    frame.chandle(value)?
                ));
            }
            let function = match ctx.model.containers[*container].kind {
                IrContainerKind::Dynamic => "llg_dyn_value_set_chandle",
                IrContainerKind::Queue { .. } => "llg_queue_value_set_chandle",
                IrContainerKind::Associative { .. } => "llg_assoc_value_set_integral_chandle",
            };
            format!(
                "    (void){function}(&{}, {}, {});\n",
                name(frame, *container)?,
                operand(frame, owners, index)?.code,
                frame.chandle(value)?
            )
        }
        IrContainerStmt::SetNested {
            container,
            indices,
            value,
        } => format!(
            "    (void){}(&{}, {}, {}, {});\n",
            match ctx.model.containers[*container].kind {
                IrContainerKind::Dynamic => "llg_dyn_value_set_nested",
                IrContainerKind::Queue { .. } => "llg_queue_value_set_nested",
                IrContainerKind::Associative { .. } => "llg_assoc_value_set_nested_integral",
            },
            name(frame, *container)?,
            super::indices(frame, owners, indices)?,
            indices.len(),
            operand(frame, owners, value)?.code
        ),
        IrContainerStmt::SetNestedReal {
            container,
            indices,
            value,
        } => {
            let indices_code = super::indices(frame, owners, indices)?;
            let rendered = operand(frame, owners, value)?;
            let value = if rendered.width == 0 {
                rendered.code
            } else {
                format!("sv4_to_real({})", rendered.code)
            };
            format!(
                "    (void){}(&{}, {}, {}, {});\n",
                match ctx.model.containers[*container].kind {
                    IrContainerKind::Dynamic => "llg_dyn_value_set_nested_real",
                    IrContainerKind::Queue { .. } => "llg_queue_value_set_nested_real",
                    IrContainerKind::Associative { .. } =>
                        "llg_assoc_value_set_nested_integral_real",
                },
                name(frame, *container)?,
                indices_code,
                indices.len(),
                value
            )
        }
        IrContainerStmt::SetNestedString {
            container,
            indices,
            value,
        } => format!(
            "    (void){}(&{}, {}, {}, {});\n",
            match ctx.model.containers[*container].kind {
                IrContainerKind::Dynamic => "llg_dyn_value_set_nested_string",
                IrContainerKind::Queue { .. } => "llg_queue_value_set_nested_string",
                IrContainerKind::Associative { .. } => "llg_assoc_value_set_nested_integral_string",
            },
            name(frame, *container)?,
            super::indices(frame, owners, indices)?,
            indices.len(),
            text_operand(frame, strings, value)?
        ),
        IrContainerStmt::SetNestedChandle {
            container,
            indices,
            value,
        } => format!(
            "    (void){}(&{}, {}, {}, {});\n",
            match ctx.model.containers[*container].kind {
                IrContainerKind::Dynamic => "llg_dyn_value_set_nested_chandle",
                IrContainerKind::Queue { .. } => "llg_queue_value_set_nested_chandle",
                IrContainerKind::Associative { .. } =>
                    "llg_assoc_value_set_nested_integral_chandle",
            },
            name(frame, *container)?,
            super::indices(frame, owners, indices)?,
            indices.len(),
            frame.chandle(value)?
        ),
        IrContainerStmt::ExtendNested { container, indices } => format!(
            "    (void){}(&{}, {}, {});\n",
            match ctx.model.containers[*container].kind {
                IrContainerKind::Dynamic => "llg_dyn_value_extend_nested",
                IrContainerKind::Queue { .. } => "llg_queue_value_extend_nested",
                IrContainerKind::Associative { .. } => "llg_assoc_value_extend_nested_integral",
            },
            name(frame, *container)?,
            super::indices(frame, owners, indices)?,
            indices.len()
        ),
        IrContainerStmt::SetContainer {
            container,
            indices,
            source,
        } => {
            let source_is_packed = ctx.model.containers[*source].element.is_packed();
            let function = match ctx.model.containers[*container].kind {
                IrContainerKind::Dynamic => {
                    if source_is_packed {
                        "llg_dyn_value_set_nested_container_from_packed"
                    } else {
                        "llg_dyn_value_set_nested_container"
                    }
                }
                IrContainerKind::Queue { .. } => {
                    if source_is_packed {
                        "llg_queue_value_set_nested_container_from_packed"
                    } else {
                        "llg_queue_value_set_nested_container"
                    }
                }
                IrContainerKind::Associative { .. } => {
                    if source_is_packed {
                        "llg_assoc_value_set_nested_integral_container_from_packed"
                    } else {
                        "llg_assoc_value_set_nested_integral_container"
                    }
                }
            };
            let source = format!("&{}", name(frame, *source)?);
            format!(
                "    (void){function}(&{}, {}, {}, {source});\n",
                name(frame, *container)?,
                super::indices(frame, owners, indices)?,
                indices.len(),
            )
        }
        IrContainerStmt::SetDefault { container, value } => {
            let function = if ctx.model.containers[*container].element.is_packed() {
                "llg_assoc_set_default"
            } else if ctx.model.containers[*container].element.is_real() {
                "llg_assoc_value_set_default_real"
            } else {
                return Err("packed expression cannot initialize this associative default".into());
            };
            let rendered = operand(frame, owners, value)?;
            let value =
                if ctx.model.containers[*container].element.is_packed() || rendered.width == 0 {
                    rendered.code
                } else {
                    format!("sv4_to_real({})", rendered.code)
                };
            format!(
                "    {function}(&{}, {});\n",
                name(frame, *container)?,
                value
            )
        }
        IrContainerStmt::SetDefaultString { container, value } => format!(
            "    llg_assoc_value_set_default_string(&{}, {});\n",
            name(frame, *container)?,
            text_operand(frame, strings, value)?
        ),
        IrContainerStmt::SetDefaultChandle { container, value } => format!(
            "    llg_assoc_value_set_default_chandle(&{}, {});\n",
            name(frame, *container)?,
            frame.chandle(value)?
        ),
        IrContainerStmt::ResetDefault(container) => {
            let function = if ctx.model.containers[*container].element.is_packed() {
                "llg_assoc_reset_default"
            } else {
                "llg_assoc_value_reset_default"
            };
            format!("    {function}(&{});\n", name(frame, *container)?)
        }
        IrContainerStmt::CopyDefault { dst, src } => {
            let function = if ctx.model.containers[*dst].element.is_packed() {
                "llg_assoc_copy_default"
            } else {
                "llg_assoc_value_copy_default"
            };
            format!(
                "    {function}(&{}, &{});\n",
                name(frame, *dst)?,
                name(frame, *src)?
            )
        }
        IrContainerStmt::SetString {
            container,
            key,
            value,
        } => format!(
            "    (void)llg_owned_assoc_set_string(&{}, {}, {});\n",
            name(frame, *container)?,
            key_operand(frame, strings, key)?,
            operand(frame, owners, value)?.code
        ),
        IrContainerStmt::SetStringReal {
            container,
            key,
            value,
        } => {
            let key_code = key_operand(frame, strings, key)?;
            let rendered = operand(frame, owners, value)?;
            let value = if rendered.width == 0 {
                rendered.code
            } else {
                format!("sv4_to_real({})", rendered.code)
            };
            format!(
                "    (void)llg_owned_assoc_value_set_real(&{}, {}, {});\n",
                name(frame, *container)?,
                key_code,
                value
            )
        }
        IrContainerStmt::SetStringString {
            container,
            key,
            value,
        } => format!(
            "    (void)llg_owned_assoc_value_set_string(&{}, {}, {});\n",
            name(frame, *container)?,
            key_operand(frame, strings, key)?,
            text_operand(frame, strings, value)?
        ),
        IrContainerStmt::SetStringChandle {
            container,
            key,
            value,
        } => format!(
            "    (void)llg_owned_assoc_value_set_chandle(&{}, {}, {});\n",
            name(frame, *container)?,
            key_operand(frame, strings, key)?,
            frame.chandle(value)?
        ),
        IrContainerStmt::QueuePushFront { container, value } => format!(
            "    {}(&{}, {});\n",
            if ctx.model.containers[*container].element.is_packed() {
                "llg_queue_push_front"
            } else {
                "llg_queue_value_push_front_real"
            },
            name(frame, *container)?,
            {
                let rendered = operand(frame, owners, value)?;
                if ctx.model.containers[*container].element.is_real() && rendered.width != 0 {
                    format!("sv4_to_real({})", rendered.code)
                } else {
                    rendered.code
                }
            }
        ),
        IrContainerStmt::QueuePushBack { container, value } => format!(
            "    {}(&{}, {});\n",
            if ctx.model.containers[*container].element.is_packed() {
                "llg_queue_push_back"
            } else {
                "llg_queue_value_push_back_real"
            },
            name(frame, *container)?,
            {
                let rendered = operand(frame, owners, value)?;
                if ctx.model.containers[*container].element.is_real() && rendered.width != 0 {
                    format!("sv4_to_real({})", rendered.code)
                } else {
                    rendered.code
                }
            }
        ),
        IrContainerStmt::QueuePushFrontString { container, value } => format!(
            "    llg_queue_value_push_front_string(&{}, {});\n",
            name(frame, *container)?,
            text_operand(frame, strings, value)?
        ),
        IrContainerStmt::QueuePushBackString { container, value } => format!(
            "    llg_queue_value_push_back_string(&{}, {});\n",
            name(frame, *container)?,
            text_operand(frame, strings, value)?
        ),
        IrContainerStmt::QueuePushFrontChandle { container, value } => format!(
            "    llg_queue_value_push_front_chandle(&{}, {});\n",
            name(frame, *container)?,
            frame.chandle(value)?
        ),
        IrContainerStmt::QueuePushBackChandle { container, value } => format!(
            "    llg_queue_value_push_back_chandle(&{}, {});\n",
            name(frame, *container)?,
            frame.chandle(value)?
        ),
        IrContainerStmt::QueuePushFrontContainer { container, source }
            if assoc_source(ctx, *source) =>
        {
            format!(
                "    llg_queue_value_push_assoc(&{}, 0, &{});\n",
                name(frame, *container)?,
                name(frame, *source)?
            )
        }
        IrContainerStmt::QueuePushBackContainer { container, source }
            if assoc_source(ctx, *source) =>
        {
            format!(
                "    llg_queue_value_push_assoc(&{}, 1, &{});\n",
                name(frame, *container)?,
                name(frame, *source)?
            )
        }
        IrContainerStmt::QueuePushFrontContainer { container, source } => {
            let function = if ctx.model.containers[*source].element.is_packed() {
                "llg_queue_value_push_front_container_from_packed"
            } else {
                "llg_queue_value_push_front_container"
            };
            format!(
                "    {function}(&{}, &{});\n",
                name(frame, *container)?,
                name(frame, *source)?
            )
        }
        IrContainerStmt::QueuePushBackContainer { container, source } => {
            let function = if ctx.model.containers[*source].element.is_packed() {
                "llg_queue_value_push_back_container_from_packed"
            } else {
                "llg_queue_value_push_back_container"
            };
            format!(
                "    {function}(&{}, &{});\n",
                name(frame, *container)?,
                name(frame, *source)?
            )
        }
        IrContainerStmt::QueueInsert {
            container,
            index,
            value,
        } => format!(
            "    (void){}(&{}, {}, {});\n",
            if ctx.model.containers[*container].element.is_packed() {
                "llg_queue_insert"
            } else {
                "llg_queue_value_insert_real"
            },
            name(frame, *container)?,
            operand(frame, owners, index)?.code,
            {
                let rendered = operand(frame, owners, value)?;
                if ctx.model.containers[*container].element.is_real() && rendered.width != 0 {
                    format!("sv4_to_real({})", rendered.code)
                } else {
                    rendered.code
                }
            }
        ),
        IrContainerStmt::QueueInsertString {
            container,
            index,
            value,
        } => format!(
            "    (void)llg_queue_value_insert_string(&{}, {}, {});\n",
            name(frame, *container)?,
            operand(frame, owners, index)?.code,
            text_operand(frame, strings, value)?
        ),
        IrContainerStmt::QueueInsertChandle {
            container,
            index,
            value,
        } => format!(
            "    (void)llg_queue_value_insert_chandle(&{}, {}, {});\n",
            name(frame, *container)?,
            operand(frame, owners, index)?.code,
            frame.chandle(value)?
        ),
        IrContainerStmt::QueueInsertContainer {
            container,
            index,
            source,
        } if assoc_source(ctx, *source) => format!(
            "    (void)llg_queue_value_insert_assoc(&{}, {}, &{});\n",
            name(frame, *container)?,
            operand(frame, owners, index)?.code,
            name(frame, *source)?
        ),
        IrContainerStmt::QueueInsertContainer {
            container,
            index,
            source,
        } => {
            let function = if ctx.model.containers[*source].element.is_packed() {
                "llg_queue_value_insert_container_from_packed"
            } else {
                "llg_queue_value_insert_container"
            };
            format!(
                "    (void){function}(&{}, {}, &{});\n",
                name(frame, *container)?,
                operand(frame, owners, index)?.code,
                name(frame, *source)?
            )
        }
        IrContainerStmt::SetElementItems {
            container,
            slot,
            items,
        } => {
            let IrValueSlot::Element { indices, .. } = slot else {
                return Err("in-place element items need an element slot".to_owned());
            };
            let target = name(frame, *container)?;
            let position = match indices.as_slice() {
                [index] => dyn_position(index),
                _ => None,
            };
            let element = match position {
                Some(position) => format!("llg_dyn_value_element_at(&{target}, {position}ULL)"),
                None => {
                    let list = super::indices(frame, owners, indices)?;
                    format!(
                        "llg_dyn_value_element_cell(&{target}, {list}, {})",
                        indices.len()
                    )
                }
            };
            let mut stores = String::new();
            let element_type = &ctx.model.containers[*container].element;
            for item in items {
                let leaf = element_item(element_type, &item.path)?;
                let store = match &item.value {
                    IrElementItemValue::Packed(value) => {
                        let value = operand(frame, owners, value)?.code;
                        format!("llg_value_item_set_packed(&{leaf}, {value})")
                    }
                    IrElementItemValue::Real(value) => {
                        let rendered = operand(frame, owners, value)?;
                        let value = if rendered.width == 0 {
                            rendered.code
                        } else {
                            format!("sv4_to_real({})", rendered.code)
                        };
                        format!("llg_value_item_set_real(&{leaf}, {value})")
                    }
                    IrElementItemValue::String(text) => match frame.string_address(text)? {
                        Some(address) => {
                            format!("llg_value_item_set_string(&{leaf}, {address})")
                        }
                        None => {
                            let code = text_operand(frame, strings, text)?;
                            format!("llg_value_item_take_string(&{leaf}, {code})")
                        }
                    },
                    IrElementItemValue::Chandle(value) => {
                        let value = frame.chandle(value)?;
                        format!("llg_value_item_set_handle(&{leaf}, {value})")
                    }
                };
                stores.push_str(&format!("            changed |= {store};\n"));
            }
            format!(
                "    {{\n        llg_value_t* _llg_element = {element};\n        if (_llg_element) {{\n            int32_t changed = 0;\n{stores}            if (changed) llg_dyn_value_touch(&{target});\n        }}\n    }}\n"
            )
        }
        IrContainerStmt::SetValue {
            container,
            slot,
            value,
        } => {
            let root = frame.native_value_read(*value)?;
            let target = name(frame, *container)?;
            let kind = ctx.model.containers[*container].kind.clone();
            let call = match (slot, kind) {
                (IrValueSlot::Element { key: Some(key), .. }, _) => {
                    let key = key_operand(frame, strings, key)?;
                    format!(
                        "llg_assoc_value_set_element_string(&{target}, ({key}).data, ({key}).len, {root})"
                    )
                }
                (IrValueSlot::Element { indices, .. }, kind) => {
                    let list = super::indices(frame, owners, indices)?;
                    // A whole unpacked-array element of a queue or dynamic
                    // array has the index rules of its cells (S07-D19).
                    let storage = &ctx.model.containers[*container];
                    let row = matches!(storage.element, IrContainerElement::FixedArray { .. })
                        && storage.initial_size.is_none()
                        && indices.len() == 1;
                    let (function, miss) = match kind {
                        IrContainerKind::Dynamic => (
                            "llg_dyn_value_set_element",
                            row.then(|| {
                                format!("(void)llg_dyn_value_cell_miss(&{target}, {list}[0], 1)")
                            }),
                        ),
                        IrContainerKind::Queue { .. } => (
                            "llg_queue_value_set_element",
                            row.then(|| {
                                format!("llg_queue_value_store_miss(&{target}, {list}[0])")
                            }),
                        ),
                        IrContainerKind::Associative { .. } => {
                            ("llg_assoc_value_set_element_integral", None)
                        }
                    };
                    let call = format!("{function}(&{target}, {list}, {}, {root})", indices.len());
                    if let Some(miss) = miss {
                        return Ok(format!("    if (!{call}) {miss};\n"));
                    }
                    call
                }
                (IrValueSlot::PushFront, _) => {
                    format!("llg_queue_value_push_value(&{target}, 0, {root})")
                }
                (IrValueSlot::PushBack, _) => {
                    format!("llg_queue_value_push_value(&{target}, 1, {root})")
                }
                (IrValueSlot::Insert(index), _) => format!(
                    "llg_queue_value_insert_value(&{target}, {}, {root})",
                    operand(frame, owners, index)?.code
                ),
                (IrValueSlot::PopFront | IrValueSlot::PopBack, _) => {
                    return Err("a pop slot cannot receive a value".into())
                }
            };
            format!("    (void){call};\n")
        }
        IrContainerStmt::GetValue {
            container,
            slot,
            value,
        } => {
            if frame.read_only_callback
                && matches!(slot, IrValueSlot::PopFront | IrValueSlot::PopBack)
            {
                return Err(pending("mutating container query in a read-only callback"));
            }
            let root = frame.native_value_address(*value)?;
            let target = name(frame, *container)?;
            let kind = ctx.model.containers[*container].kind.clone();
            let element = match (slot, kind) {
                (IrValueSlot::Element { key: Some(key), .. }, _) => {
                    let key = key_operand(frame, strings, key)?;
                    format!("llg_assoc_value_read_string(&{target}, ({key}).data, ({key}).len)")
                }
                (IrValueSlot::Element { indices, .. }, kind) => {
                    let list = super::indices(frame, owners, indices)?;
                    match kind {
                        IrContainerKind::Dynamic => format!(
                            "llg_dyn_value_element(&{target}, {list}, {})",
                            indices.len()
                        ),
                        IrContainerKind::Queue { .. } => format!(
                            "llg_queue_value_element(&{target}, {list}, {})",
                            indices.len()
                        ),
                        IrContainerKind::Associative { .. } => format!(
                            "llg_assoc_value_read_integral(&{target}, {list}, {})",
                            indices.len()
                        ),
                    }
                }
                (IrValueSlot::PopFront, _) => {
                    return Ok(format!(
                        "    llg_queue_value_pop_value(&{target}, 0, {root});\n"
                    ))
                }
                (IrValueSlot::PopBack, _) => {
                    return Ok(format!(
                        "    llg_queue_value_pop_value(&{target}, 1, {root});\n"
                    ))
                }
                _ => return Err("a push or insert slot cannot be read".into()),
            };
            format!("    llg_value_element_read({root}, {element});\n")
        }
        IrContainerStmt::ValueItemToContainer {
            root,
            items,
            container,
        }
        | IrContainerStmt::ContainerToValueItem {
            container,
            root,
            items,
        } => {
            let storage = &ctx.model.containers[*container];
            let kind = match (&storage.kind, storage.element.is_packed()) {
                (IrContainerKind::Dynamic, true) => "dyn",
                (IrContainerKind::Queue { .. }, true) => "queue",
                (IrContainerKind::Dynamic, false) => "dyn_value",
                (IrContainerKind::Queue { .. }, false) => "queue_value",
                (IrContainerKind::Associative { .. }, true) => "assoc",
                (IrContainerKind::Associative { .. }, false) => "assoc_value",
            };
            if let (IrContainerStmt::ContainerToValueItem { .. }, IrValueItemRoot::Value(value)) =
                (operation, root)
            {
                frame.note_ref_store(*value)?;
            }
            let reads = matches!(operation, IrContainerStmt::ValueItemToContainer { .. });
            let item = frame.value_item_root(root, items, !reads)?;
            let target = name(frame, *container)?;
            if reads {
                format!("    llg_value_item_to_{kind}(&{target}, {item});\n")
            } else {
                format!("    llg_value_item_from_{kind}({item}, &{target});\n")
            }
        }
        IrContainerStmt::FixedToValueItem {
            array,
            origin,
            root,
            items,
        } => {
            if let IrValueItemRoot::Value(value) = root {
                frame.note_ref_store(*value)?;
            }
            let item = frame.value_item_root(root, items, true)?;
            // One storage cell per item cell, from `origin`.
            let total =
                super::super::native_values::fixed_item_cells(frame.ctx.model, root, items)?;
            // A whole array (`origin` 0) keeps its plain cell loop.
            let cell = match origin {
                0 => "_llg_n".to_owned(),
                _ => format!("{origin}ULL + _llg_n"),
            };
            if frame.ctx.model.array(*array).real {
                let source = frame.real_column_cell(*array, &cell)?;
                let element = fixed_item_element(&item, total, "_llg_n", true);
                format!(
                    "    for (uint64_t _llg_n = 0; _llg_n < {total}ULL; ++_llg_n) {element}.value.real = *{source};\n"
                )
            } else if !frame.ctx.model.array(*array).sparse()
                && !matches!(
                    super::super::native_values::fixed_item_cell(frame.ctx.model, root, items)?,
                    IrContainerElement::Packed { .. }
                )
            {
                // A record cell holds its items' packed image.
                let cells = match (frame.dense_array_base(*array)?, origin) {
                    (base, 0) => base,
                    (base, _) => format!("({base}) + {origin}ULL"),
                };
                format!("    llg_dense_cells_items_store({item}, {cells}, {total}ULL);\n")
            } else if !frame.ctx.model.array(*array).sparse() {
                // Dense cells hold the items' own type (SV 7.6 equivalence).
                let source = frame.cell_address(*array, &cell)?;
                format!(
                    "    for (uint64_t _llg_n = 0; _llg_n < {total}ULL; ++_llg_n) (void)llg_value_item_set_packed(&({item})->value.items[_llg_n], *{source});\n"
                )
            } else {
                let source = frame.fixed_array_address(*array)?;
                format!("    llg_fixed_array_items_store({item}, {source}, {origin}ULL);\n")
            }
        }
        IrContainerStmt::RealColumnAssign {
            array,
            source,
            root,
            items,
            nba,
        } => {
            let target = frame.real_column_cell(*array, "_llg_n")?;
            let value = match (source, root) {
                (Some(source), _) => format!("*{}", frame.real_column_cell(*source, "_llg_n")?),
                (None, Some(root)) => {
                    let item = frame.value_item_root(root, items, false)?;
                    let total = frame.ctx.model.array(*array).total;
                    format!(
                        "{}.value.real",
                        fixed_item_element(&item, total, "_llg_n", false)
                    )
                }
                (None, None) => return Err("real column has no source".to_owned()),
            };
            let total = frame.ctx.model.array(*array).total;
            if let (Some(source), false) = (source, *nba) {
                let source = frame.real_column_cell(*source, "0")?;
                let target = frame.real_column_cell(*array, "0")?;
                return Ok(format!(
                    "    llg_real_column_assign({target}, {source}, {total}ULL);\n"
                ));
            }
            let store = if *nba {
                format!("llg_nba_d_after({target}, {value}, 0)")
            } else {
                format!("llg_ba_d({target}, {value})")
            };
            format!("    for (uint64_t _llg_n = 0; _llg_n < {total}ULL; ++_llg_n) {store};\n")
        }
        IrContainerStmt::NbaHoldRelease { held, delay } => {
            let ticks = match delay {
                Some(delay) => frame.delay(delay)?,
                None => "0ULL".to_owned(),
            };
            let held = frame.chandle(held)?;
            format!("    llg_nba_hold_release({held}, {ticks});\n")
        }
        IrContainerStmt::ContainerNonblocking { target, src, delay } => {
            let storage = &ctx.model.containers[*src];
            let kind = match (&storage.kind, storage.element.is_packed()) {
                (IrContainerKind::Dynamic, true) => "LLG_NBA_CONTAINER_DYN",
                (IrContainerKind::Queue { .. }, true) => "LLG_NBA_CONTAINER_QUEUE",
                (IrContainerKind::Associative { .. }, true) => "LLG_NBA_CONTAINER_ASSOC",
                (IrContainerKind::Dynamic, false) => "LLG_NBA_CONTAINER_DYN_VALUE",
                (IrContainerKind::Queue { .. }, false) => "LLG_NBA_CONTAINER_QUEUE_VALUE",
                (IrContainerKind::Associative { .. }, false) => "LLG_NBA_CONTAINER_ASSOC_VALUE",
            };
            let target = match target {
                Some(target) => format!("&{}", name(frame, *target)?),
                None => "NULL".to_owned(),
            };
            let source = name(frame, *src)?;
            let ticks = match delay {
                Some(delay) => frame.delay(delay)?,
                None => "0ULL".to_owned(),
            };
            format!("    llg_container_nba_after({kind}, {target}, &{source}, {ticks});\n")
        }
        IrContainerStmt::DeleteIndex { container, index } => {
            let method = match ctx.model.containers[*container].kind {
                IrContainerKind::Queue { .. }
                    if ctx.model.containers[*container].element.is_packed() =>
                {
                    "llg_queue_delete_index"
                }
                IrContainerKind::Queue { .. } => "llg_queue_value_delete_index",
                IrContainerKind::Associative { .. }
                    if ctx.model.containers[*container].element.is_packed() =>
                {
                    "llg_assoc_delete_integral"
                }
                IrContainerKind::Associative { .. } => "llg_assoc_value_delete_integral",
                IrContainerKind::Dynamic => {
                    return Err("dynamic-array delete method does not take an index".into())
                }
            };
            format!(
                "    (void){method}(&{}, {});\n",
                name(frame, *container)?,
                operand(frame, owners, index)?.code
            )
        }
        IrContainerStmt::DeleteString { container, key } => format!(
            "    (void){}(&{}, {});\n",
            if ctx.model.containers[*container].element.is_packed() {
                "llg_owned_assoc_delete_string"
            } else {
                "llg_owned_assoc_value_delete_string"
            },
            name(frame, *container)?,
            key_operand(frame, strings, key)?
        ),
    })
}

/// Whether a nonblocking array write replaces the whole target.
fn dst_start_whole(operation: &IrContainerStmt) -> bool {
    matches!(
        operation,
        IrContainerStmt::Nonblocking {
            dst_start: None,
            ..
        }
    )
}

impl Frame<'_, '_> {
    /// Address of cell `index` of a real column.
    pub(in crate::sim::emit_c::owned) fn real_column_cell(
        &mut self,
        array: usize,
        index: &str,
    ) -> Result<String, String> {
        let info = self.ctx.model.array(array);
        if info.activation {
            Ok(format!(
                "(&({})[{index}])",
                self.fixed_array_address(array)?
            ))
        } else {
            Ok(format!("({})", self.cell_address(array, index)?))
        }
    }
}

/// The call that names the item the next update of a located write targets.
/// Its operands are values: indices, positions and the addresses of storage.
pub(in crate::sim::emit_c::owned) fn locate_request(
    frame: &mut Frame<'_, '_>,
    root: &IrValueItemRoot,
    items: &[u32],
    selects: &[IrItemSelect],
    owners: &mut Vec<Value>,
) -> Result<String, String> {
    let ctx = frame.ctx;
    let mut list = items.iter().map(u32::to_string).collect::<Vec<_>>();
    for select in selects {
        let position = frame.item_position(&select.indices, &select.dimensions)?;
        list[select.slot] = format!("llg_native_item_step({position})");
    }
    let list = list.join(", ");
    let items = format!("(const uint32_t[]){{ {list} }}, {}", items.len());
    Ok(match root {
        IrValueItemRoot::Value(value) => {
            // An observed record's marker toggles when the write
            // commits, not now: nothing has changed yet.
            frame.note_formal_store(*value)?;
            let root = frame.native_value_read(*value)?;
            let mut locate = format!("    llg_nba_locate_value({root}, {items});\n");
            if let Some(marker) = frame.record_marker(*value, true)? {
                locate.push_str(&format!("    llg_nba_locate_marker({marker});\n"));
            }
            locate
        }
        IrValueItemRoot::Element(crate::sim::ir::IrChandleExpr::ContainerElement {
            container,
            indices,
            key: None,
            ..
        }) if matches!(
            ctx.model.containers[*container].kind,
            IrContainerKind::Dynamic
        ) =>
        {
            let list = super::indices(frame, owners, indices)?;
            format!(
                "    llg_nba_locate_element(&{}, {list}, {}, {items});\n",
                name(frame, *container)?,
                indices.len()
            )
        }
        IrValueItemRoot::Element(_) | IrValueItemRoot::AssocDefault(_) => {
            return Err("nonblocking item root must be a fixed-array element".into())
        }
    })
}
