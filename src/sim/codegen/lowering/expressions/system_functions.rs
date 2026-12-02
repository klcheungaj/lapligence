//! System functions.

use super::*;
use crate::sim::legacy_unsupported::{self, LegacyFamily};

/// Explain why a lowered sampled-value argument has no sampled storage. A
/// read of automatic storage (a procedural local, formal or automatic array)
/// is illegal (SV 16.9.3: argument variables shall be static); other forms,
/// such as elements of queues, dynamic and associative arrays, are legal or
/// left to the type check but unsupported. `location` is the argument's
/// source position; `cause` names a container element read.
fn sampled_argument_error(
    model: &IrModel,
    name: &str,
    scope_path: &str,
    location: &str,
    argument: &IrExpr,
    cause: Option<&str>,
) -> String {
    let mut automatic = false;
    let mut probe = argument.clone();
    crate::sim::opt::walk_expr_mut(&mut probe, &mut |expression| {
        automatic |= match expression.kind() {
            IrExprKind::FormalRead(_) => true,
            IrExprKind::LocalRead(name) => !name.starts_with("llg_sequence_local_read("),
            IrExprKind::ArrayRead { arr, .. } => !model.arrays[*arr].sampleable_cells(),
            _ => false,
        };
    });
    if automatic {
        format!(
            "{name} argument reads an automatic variable in `{scope_path}`: variables in \
             sampled-value arguments shall be static (SV 16.9.3)"
        )
    } else if let Some(cause) = cause {
        crate::sim::codegen::error::located(
            location,
            format!(
                "{name} argument selecting a container element in `{scope_path}` is not \
                 supported: {cause}"
            ),
        )
    } else {
        crate::sim::codegen::error::located(
            location,
            format!(
                "{name} argument in `{scope_path}` is not supported: it must be a static packed \
                 or real expression"
            ),
        )
    }
}

/// The clock-resolution functions name an event or a condition, not a
/// value: `$global_clock` is lowered as an assertion or sampled-value
/// clocking event (14.14) and `$inferred_clock`/`$inferred_disable` as the
/// clocking event or `disable iff` condition a property or sequence formal
/// defaults to (16.15.7). Anywhere else they are rejected at the call, never
/// sent to VPI, which cannot provide them. Other built-ins without a lowering
/// (the informative Annex D services such as `$key`, `$reset_count` and
/// `$list`; `$sreadmemb/$sreadmemh` are built-ins since ADV-026 and
/// `$sdf_annotate` since ADV-012) stay
/// on the VPI path, where an application may provide them (IEEE 1800-2009
/// 36.3.2) and a call nobody registers stops the run at startup naming its
/// source position. Keep
/// `tests/fixtures/sim/feature_completion/sim_099/builtin_inventory.tsv` in step.
fn clock_resolution_reference(name: &str) -> Option<&'static str> {
    Some(match name {
        "$global_clock" => "IEEE 1800-2009 14.14",
        "$inferred_clock" | "$inferred_disable" => "IEEE 1800-2009 16.15.7",
        _ => return None,
    })
}

impl<'a> Codegen<'a> {
    /// Classify a sampled-value argument by its declared type before it is
    /// lowered, so a non-integral operand gets a specific diagnostic instead
    /// of being coerced or failing in a generic reference path. SV 16.6.1
    /// excludes noninteger (checked after lowering; llg serves real `$past`,
    /// `$stable` and `$changed`, AA-D8), string, event, chandle, class, associative
    /// and dynamic array operands from sampled expressions; fixed unpacked
    /// arrays and unpacked structures are legal but have no sampled storage
    /// yet.
    fn check_sampled_argument_type(
        &self,
        scope_path: &str,
        name: &str,
        node: NodeId,
    ) -> Result<(), String> {
        use crate::core::db::{AggregateKind, ArrayKind, TypeShape};
        let Some(descriptor) = self.query_descriptor(node) else {
            return Ok(());
        };
        let illegal = |what: &str| {
            Err(format!(
                "{name} argument of type `{}` is illegal in `{scope_path}`: sampled expressions \
                 exclude {what} operands (SV 16.6.1)",
                descriptor.name
            ))
        };
        let unsupported = |what: &str| {
            Err(format!(
                "{name} argument of type `{}` in `{scope_path}` is not supported: sampled \
                 histories hold packed integral and real values, not {what}",
                descriptor.name
            ))
        };
        match &descriptor.shape {
            TypeShape::String => illegal("string"),
            TypeShape::Opaque { .. } => illegal("event, chandle, class and other handle"),
            TypeShape::Container {
                array: ArrayKind::Dynamic | ArrayKind::Associative(_),
                ..
            } => illegal("dynamic and associative array"),
            TypeShape::Container { .. } => unsupported("queues"),
            TypeShape::FixedArray { .. } => unsupported("unpacked arrays"),
            TypeShape::Aggregate(layout)
                if matches!(
                    layout.kind,
                    AggregateKind::UnpackedStruct | AggregateKind::UnpackedUnion
                ) =>
            {
                unsupported("unpacked structures")
            }
            _ => Ok(()),
        }
    }

    /// A checker formal read in checker procedural code stands for the
    /// sampled value of its actual argument (IEEE 1800-2009 17.3). Context
    /// value functions are resolved by the assertion lowering instead.
    pub(in super::super) fn checker_formal_read(
        &mut self,
        scope_path: &str,
        node: NodeId,
    ) -> Result<Option<IrExpr>, String> {
        if self.db.checker_actual(node).is_none()
            || matches!(
                self.kind(node),
                NodeKind::SysCall { name } if name == "$inferred_clock" || name == "$inferred_disable"
            )
        {
            return Ok(None);
        }
        self.checker_sampling = false;
        let value = self.lower_sampled_func_expr(scope_path, "$sampled", &[node]);
        self.checker_sampling = true;
        value.map(Some).map_err(|error| {
            self.locate_error(
                node,
                format!(
                    "checker formal stands for the sampled value of its actual argument \
                     (IEEE 1800-2009 17.3), which llg cannot sample: {error}"
                ),
            )
        })
    }

    fn lower_sampled_func_expr(
        &mut self,
        scope_path: &str,
        name: &str,
        args: &[NodeId],
    ) -> Result<IrExpr, String> {
        use crate::sim::ir::{IrSampledCall, IrSampledFunc};

        if name == "$sampled" {
            let [argument] = args else {
                return Err(format!(
                    "$sampled requires exactly one argument in `{scope_path}`"
                ));
            };
            self.check_sampled_argument_type(scope_path, name, *argument)?;
            let location = self.source_location(*argument);
            let argument = self.lower_expr(scope_path, *argument)?;
            if !self.sampled_compatible(&argument) {
                if let Some(violation) = self.assertion_calls_violation(&argument) {
                    return Err(crate::sim::codegen::error::located(&location, violation));
                }
                return Err(sampled_argument_error(
                    &self.model,
                    name,
                    scope_path,
                    &location,
                    &argument,
                    Self::unsampled_element_cause(&argument),
                ));
            }
            // Wherever the call is, its argument reads Preponed values.
            super::super::assertions::note_sampled_cell_reads(
                &argument,
                &mut self.sampled_cell_arrays,
            );
            super::super::assertions::note_sampled_callees(&argument, &mut self.sampled_callees);
            // Outside an assertion `$sampled` still returns the Preponed
            // value (SV 16.9.3): register every signal it reads. A real keeps
            // its numeric snapshot; a packed value needs no history.
            let mut reads = std::collections::BTreeSet::new();
            super::super::assertions::sampled_signal_reads(&self.model, &argument, &mut reads);
            for signal in reads {
                if matches!(self.model.signals[signal].ty, IrType::Real { .. }) {
                    self.sampled_real_signals.insert(signal);
                } else if self.model.signals[signal].ty.width() != 0 {
                    self.sampled_value_signals.insert(signal);
                }
            }
            return Ok(IrExpr::new(
                IrExprKind::SysFunc(Box::new(IrSysFunc::Sampled(IrSampledCall::new(
                    IrSampledFunc::Sampled,
                    argument.clone(),
                    None,
                    0,
                )))),
                argument.width,
                argument.signed,
                None,
            ));
        }

        let (kind, global, future) = match name {
            "$rose" => (IrSampledFunc::Rose, false, false),
            "$fell" => (IrSampledFunc::Fell, false, false),
            "$stable" => (IrSampledFunc::Stable, false, false),
            "$changed" => (IrSampledFunc::Changed, false, false),
            "$past" => (IrSampledFunc::Past, false, false),
            "$past_gclk" => (IrSampledFunc::Past, true, false),
            "$rose_gclk" => (IrSampledFunc::Rose, true, false),
            "$fell_gclk" => (IrSampledFunc::Fell, true, false),
            "$stable_gclk" => (IrSampledFunc::Stable, true, false),
            "$changed_gclk" => (IrSampledFunc::Changed, true, false),
            "$future_gclk" => (IrSampledFunc::Future, true, true),
            "$rising_gclk" => (IrSampledFunc::Rising, true, true),
            "$falling_gclk" => (IrSampledFunc::Falling, true, true),
            "$steady_gclk" => (IrSampledFunc::Steady, true, true),
            "$changing_gclk" => (IrSampledFunc::Changing, true, true),
            _ => return Err(format!("unsupported sampled-value function `{name}`")),
        };

        let expected = if kind == IrSampledFunc::Past && !global {
            1..=4
        } else if global {
            1..=1
        } else {
            1..=2
        };
        if !expected.contains(&args.len()) {
            return Err(format!(
                "{name} has invalid argument count in `{scope_path}`"
            ));
        }
        self.check_sampled_argument_type(scope_path, name, args[0])?;
        let argument = self.lower_expr(scope_path, args[0])?;
        if !self.sampled_compatible(&argument) {
            let location = self.source_location(args[0]);
            if let Some(violation) = self.assertion_calls_violation(&argument) {
                return Err(crate::sim::codegen::error::located(&location, violation));
            }
            return Err(sampled_argument_error(
                &self.model,
                name,
                scope_path,
                &location,
                &argument,
                Self::unsampled_element_cause(&argument),
            ));
        }
        // An active free checker variable is read with its current value,
        // not sampled (17.7.2); a history of its sampled values would
        // contradict that, so llg rejects it rather than choose one.
        if !self.model.free_variables.is_empty() {
            let mut reads = std::collections::BTreeSet::new();
            super::super::assertions::sampled_signal_reads(&self.model, &argument, &mut reads);
            if let Some(signal) = reads
                .into_iter()
                .find(|signal| self.model.reads_current_value(*signal))
            {
                return Err(crate::sim::codegen::error::located(
                    &self.source_location(args[0]),
                    format!(
                        "{name} of active free checker variable `{}` is not supported: llg reads \
                         active free variables with their current value (IEEE 1800-2009 17.7.2) \
                         and keeps no sampled history of them",
                        self.free_variable_names
                            .get(&signal)
                            .map_or("", String::as_str)
                    ),
                ));
            }
        }
        // SV 16.9.3: "expression1 and expression2 may be any expression
        // allowed in assertions", and 16.6.1 excludes noninteger operands
        // there. By user decision (AA-D8) llg serves `$past`, `$stable` and
        // `$changed` of real values as industry-standard behaviour does; a
        // real anywhere in the argument of `$rose`/`$fell` (whose LSB a real
        // lacks) or of a global clocking function stays illegal (AA-D7).
        // (`$sampled(e)` is `e` itself and keeps real operands.)
        let real_served = !global
            && matches!(
                kind,
                IrSampledFunc::Past | IrSampledFunc::Stable | IrSampledFunc::Changed
            );
        if !real_served {
            let mut has_real = false;
            crate::sim::opt::walk_expr_mut(&mut argument.clone(), &mut |expression| {
                has_real |= expression.is_real();
            });
            if has_real {
                return Err(format!(
                    "{name} of a real expression is illegal in `{scope_path}`: sampled-value \
                     functions exclude noninteger (shortreal, real, realtime) operands (SV 16.6.1)"
                ));
            }
        }
        // A real argument's history holds its exact 64-bit IEEE image:
        // `$past` decodes it, and `$stable`/`$changed` compare the images bit
        // for bit (AA-D8), so -0.0 differs from 0.0 and a NaN equals the same
        // NaN. A packed argument that reads reals (`$past(int'(r))`) keeps its
        // packed history.
        let real = argument.is_real();
        let argument = if real {
            IrExpr::new(
                IrExprKind::SysFunc(Box::new(IrSysFunc::RealToBits(Box::new(argument)))),
                64,
                false,
                None,
            )
        } else {
            argument
        };

        let mut ticks = 0;
        let mut gate = None;
        let mut explicit_clock = None;
        if kind == IrSampledFunc::Past && !global {
            if let Some(node) = args.get(1) {
                if !matches!(self.kind(*node), NodeKind::Expr(ExprKind::Other)) {
                    let value = self.eval_bound_i128(*node).map_err(|_| {
                        format!("$past tick count must be a positive constant in `{scope_path}`")
                    })?;
                    ticks = u64::try_from(value).map_err(|_| {
                        format!("$past tick count is outside the supported range in `{scope_path}`")
                    })?;
                    if ticks == 0 {
                        return Err(format!(
                            "$past tick count must be positive in `{scope_path}`"
                        ));
                    }
                }
            }
            if ticks == 0 {
                ticks = 1;
            }
            if let Some(node) = args.get(2) {
                if !matches!(self.kind(*node), NodeKind::Expr(ExprKind::Other)) {
                    gate = Some(self.lower_boolean_expr(scope_path, *node)?);
                }
            }
            explicit_clock = args.get(3).copied();
        } else if !global {
            explicit_clock = args.get(1).copied();
        }
        if global && kind == IrSampledFunc::Past {
            ticks = 1;
        }

        if future {
            // SV 16.9.4: the value at the next global clock tick. The
            // enclosing assertion evaluates its clock events at that tick
            // (`finish_future_assertion`); no history domain is needed.
            let source = self.lower_global_sampled_clock(scope_path)?;
            let clock = self.intern_sampled_clock(scope_path, source, None)?;
            self.assertion_future_clock = Some(clock);
            let (width, signed) = if kind == IrSampledFunc::Future {
                (argument.width, argument.signed)
            } else {
                (1, false)
            };
            return Ok(IrExpr::new(
                IrExprKind::SysFunc(Box::new(IrSysFunc::Sampled(IrSampledCall::new(
                    kind, argument, None, 0,
                )))),
                width,
                signed,
                None,
            ));
        }
        let source = if global {
            self.lower_global_sampled_clock(scope_path)?
        } else if let Some(node) = explicit_clock {
            self.lower_sampled_clock_event(scope_path, node)?
        } else if let Some(clock) = self.sampled_clock {
            SampledClockSource::Edge(clock)
        } else {
            self.default_sampled_clock_source(scope_path)?
                .ok_or_else(|| {
                    format!(
                        "{name} requires an explicit clocking event outside a clocked assertion in `{scope_path}`"
                    )
                })?
        };
        if let Some(gate) = &gate {
            if gate.is_real() || !self.sampled_compatible(gate) {
                return Err(self.sampled_operand_error(
                    gate,
                    format!("$past gate must be a static packed expression in `{scope_path}`"),
                ));
            }
        }
        self.reject_queued_read(&argument, &format!("the argument of {name}"))?;
        if let Some(gate) = &gate {
            self.reject_queued_read(gate, &format!("the gating expression of {name}"))?;
        }
        let clock = self.intern_sampled_clock(scope_path, source, gate)?;
        let domain = self.intern_sampled_domain(clock, argument.clone(), ticks);
        let (width, signed) = if kind == IrSampledFunc::Past {
            (argument.width, argument.signed)
        } else {
            (1, false)
        };
        let call = IrExpr::new(
            IrExprKind::SysFunc(Box::new(IrSysFunc::Sampled(IrSampledCall::new(
                kind,
                argument,
                Some(domain),
                ticks,
            )))),
            width,
            signed,
            None,
        );
        Ok(if real && kind == IrSampledFunc::Past {
            IrExpr::new(
                IrExprKind::SysFunc(Box::new(IrSysFunc::BitsToReal(Box::new(call)))),
                0,
                false,
                None,
            )
        } else {
            call
        })
    }

    /// `$bits` shall not "enclose a function that returns a dynamically sized
    /// data type" (SV 20.6.2): its value needs no evaluation of the argument.
    /// `$typename` is a constant of the elaborated design.
    fn check_bits_calls(&self, scope_path: &str, node: NodeId) -> Result<(), String> {
        let dynamic = self.is_string_expr(scope_path, node)
            || self.query_descriptor(node).is_some_and(|descriptor| {
                matches!(
                    descriptor.shape,
                    TypeShape::String | TypeShape::Container { .. }
                )
            });
        if !dynamic {
            return Ok(());
        }
        let operands = match self.kind(node) {
            NodeKind::SysCall { name } if name == "$typename" => return Ok(()),
            NodeKind::SysCall { name }
            | NodeKind::MethodCall { name, .. }
            | NodeKind::FuncCall { name, .. } => {
                return Err(self.locate_error(
                    node,
                    format!(
                        "$bits cannot enclose `{name}`, which returns a dynamically sized type, in `{scope_path}` (SV 20.6.2)"
                    ),
                ))
            }
            NodeKind::Expr(ExprKind::Operation { operands, .. }) => operands.clone(),
            NodeKind::Expr(ExprKind::Cast { operand, .. }) => vec![*operand],
            NodeKind::Expr(ExprKind::Conditional {
                if_true, if_false, ..
            }) => vec![*if_true, *if_false],
            _ => Vec::new(),
        };
        operands
            .into_iter()
            .try_for_each(|operand| self.check_bits_calls(scope_path, operand))
    }

    /// Lower system-function expressions ($system/$clog2/$time/$stime/$bits/
    /// $signed/$unsigned); timescale scaling happens here.
    pub(in super::super) fn lower_sys_func_expr(
        &mut self,
        scope_path: &str,
        name: &str,
        call: NodeId,
    ) -> Result<IrExpr, String> {
        // A checker formal defaulting to `$inferred_disable` is the disable
        // condition where the checker is instantiated, or 1'b0 (16.15.7,
        // 17.4), wherever the checker reads it.
        if name == "$inferred_disable" {
            if let Some(actual) = self.db.checker_actual(call) {
                let condition = self
                    .db
                    .checker_instance(actual.instance)
                    .and_then(|checker| checker.default_disable);
                return match condition {
                    Some(condition) if self.checker_sampling => {
                        self.checker_sampling = false;
                        let value =
                            self.lower_sampled_func_expr(scope_path, "$sampled", &[condition]);
                        self.checker_sampling = true;
                        value
                    }
                    Some(condition) => self.lower_expr(scope_path, condition),
                    None => Ok(IrExpr::new(
                        IrExprKind::Const(
                            crate::sim::ir::IrConst::packed(
                                vec![0],
                                vec![0],
                                vec![0],
                                1,
                                false,
                                None,
                            )
                            .map_err(|error| error.to_string())?,
                        ),
                        1,
                        false,
                        None,
                    )),
                };
            }
        }
        if let Some(error) = self.clock_resolution_misuse(call, name) {
            return Err(error);
        }
        let args: Vec<NodeId> = self.node(call).children.clone();
        if matches!(
            name,
            "$sampled"
                | "$rose"
                | "$fell"
                | "$stable"
                | "$changed"
                | "$past"
                | "$past_gclk"
                | "$rose_gclk"
                | "$fell_gclk"
                | "$stable_gclk"
                | "$changed_gclk"
                | "$future_gclk"
                | "$rising_gclk"
                | "$falling_gclk"
                | "$steady_gclk"
                | "$changing_gclk"
        ) {
            return self.lower_sampled_func_expr(scope_path, name, &args);
        }
        if name == "$q_full" {
            let [q_id, status] = args.as_slice() else {
                return Err(format!(
                    "$q_full requires exactly two arguments in `{scope_path}`"
                ));
            };
            let q_id = self.lower_expr(scope_path, *q_id)?;
            if q_id.is_real() {
                return Err(format!(
                    "$q_full q_id must be a packed integer in `{scope_path}`"
                ));
            }
            let status = self.lower_stochastic_output(scope_path, *status, "$q_full status")?;
            return Ok(IrExpr::new(
                IrExprKind::SysFunc(Box::new(IrSysFunc::QFull {
                    q_id: Box::new(q_id),
                    status: Box::new(status),
                })),
                32,
                true,
                None,
            ));
        }
        if let Some(kind) = Self::legacy_random_kind(name) {
            return self.lower_legacy_random_expr(scope_path, kind, &args);
        }
        if name == "index" {
            if let Some(value) = self.fixed_reduction_index(scope_path, &args)? {
                return Ok(value);
            }
            if let Some(value) = args
                .first()
                .and_then(|receiver| self.inline_index_read(scope_path, *receiver))
            {
                return value;
            }
            if let Some(iterator) = self.container_iterator {
                let [receiver] = args.as_slice() else {
                    return Err(format!(
                        "array-method iterator index in `{scope_path}` has an invalid argument list"
                    ));
                };
                let is_iterator = matches!(
                    self.kind(*receiver),
                    NodeKind::Expr(ExprKind::Ref {
                        target: Some(target)
                    }) if *target == iterator.node
                );
                if !is_iterator {
                    return Err(format!(
                        "array-method iterator index in `{scope_path}` has an unresolved binding"
                    ));
                }
                if iterator.index_width == 0 {
                    return Err(format!(
                        "array-method iterator index in `{scope_path}` is not representable for this receiver"
                    ));
                }
                return Ok(IrExpr::new(
                    IrExprKind::LocalRead("__llg_method_index".to_owned()),
                    iterator.index_width,
                    iterator.index_signed,
                    None,
                ));
            }
        }
        use crate::sim::ir::IrMathFunc;
        let math = match name {
            "$ln" => Some(IrMathFunc::Ln),
            "$log10" => Some(IrMathFunc::Log10),
            "$exp" => Some(IrMathFunc::Exp),
            "$sqrt" => Some(IrMathFunc::Sqrt),
            "$pow" => Some(IrMathFunc::Pow),
            "$floor" => Some(IrMathFunc::Floor),
            "$ceil" => Some(IrMathFunc::Ceil),
            "$sin" => Some(IrMathFunc::Sin),
            "$cos" => Some(IrMathFunc::Cos),
            "$tan" => Some(IrMathFunc::Tan),
            "$asin" => Some(IrMathFunc::Asin),
            "$acos" => Some(IrMathFunc::Acos),
            "$atan" => Some(IrMathFunc::Atan),
            "$atan2" => Some(IrMathFunc::Atan2),
            "$hypot" => Some(IrMathFunc::Hypot),
            "$sinh" => Some(IrMathFunc::Sinh),
            "$cosh" => Some(IrMathFunc::Cosh),
            "$tanh" => Some(IrMathFunc::Tanh),
            "$asinh" => Some(IrMathFunc::Asinh),
            "$acosh" => Some(IrMathFunc::Acosh),
            "$atanh" => Some(IrMathFunc::Atanh),
            _ => None,
        };
        if let Some(kind) = math {
            if args.len() != kind.arity() {
                return Err(format!(
                    "{name} requires {} arguments in `{scope_path}`",
                    kind.arity()
                ));
            }
            let args = args
                .into_iter()
                .map(|arg| self.lower_expr(scope_path, arg))
                .collect::<Result<Vec<_>, _>>()?;
            return Ok(IrExpr::new(
                IrExprKind::SysFunc(Box::new(IrSysFunc::Math { kind, args })),
                0,
                true,
                None,
            ));
        }
        match name {
            "$urandom" => {
                if args.len() > 1 {
                    return Err(format!(
                        "$urandom accepts zero or one argument in `{scope_path}`"
                    ));
                }
                let seed = args
                    .first()
                    .map(|arg| self.lower_expr(scope_path, *arg))
                    .transpose()?;
                // 2-state `int` and `int unsigned` formals (18.13.1-18.13.2):
                // reals round and X/Z bits read as 0 (6.11.2).
                let seed = seed
                    .map(|value| ir_to_storage(value, 32, false, true))
                    .transpose()?;
                self.model.random.threads = true;
                Ok(IrExpr::new(
                    IrExprKind::SysFunc(Box::new(IrSysFunc::Urandom {
                        seed: seed.map(Box::new),
                    })),
                    32,
                    false,
                    None,
                ))
            }
            "$urandom_range" => {
                if !(1..=2).contains(&args.len()) {
                    return Err(format!(
                        "$urandom_range requires one or two arguments in `{scope_path}`"
                    ));
                }
                let max = self.lower_expr(scope_path, args[0])?;
                let max = ir_to_storage(max, 32, false, true)?;
                let min = args
                    .get(1)
                    .map(|arg| {
                        self.lower_expr(scope_path, *arg)
                            .and_then(|value| ir_to_storage(value, 32, false, true))
                    })
                    .transpose()?;
                self.model.random.threads = true;
                Ok(IrExpr::new(
                    IrExprKind::SysFunc(Box::new(IrSysFunc::UrandomRange {
                        max: Box::new(max),
                        min: min.map(Box::new),
                    })),
                    32,
                    false,
                    None,
                ))
            }
            "$cast" => self.lower_dynamic_cast(scope_path, &args, None),
            "$test$plusargs" | "$value$plusargs" => self.lower_plusarg_expr(scope_path, name, call),
            "$coverage_control" | "$coverage_get_max" | "$coverage_get" | "$coverage_merge"
            | "$coverage_save" => self.lower_coverage_api(scope_path, name, call),
            "$system" => Ok(IrExpr::new(
                IrExprKind::SysFunc(Box::new(IrSysFunc::System(
                    self.lower_system_command(scope_path, &args)?,
                ))),
                32,
                true,
                None,
            )),
            "$fopen" => {
                if args.is_empty() || args.len() > 2 {
                    return Err(format!(
                        "$fopen requires one or two string arguments in `{scope_path}`"
                    ));
                }
                let path = self.lower_string(scope_path, args[0])?;
                let mode = args
                    .get(1)
                    .map(|argument| self.lower_string(scope_path, *argument))
                    .transpose()?;
                Ok(IrExpr::new(
                    IrExprKind::SysFunc(Box::new(IrSysFunc::FileOpen { path, mode })),
                    32,
                    true,
                    None,
                ))
            }
            "$ftell" | "$feof" => {
                let [argument] = args.as_slice() else {
                    return Err(format!(
                        "{name} requires exactly one file descriptor in `{scope_path}`"
                    ));
                };
                let descriptor = self.lower_expr(scope_path, *argument)?;
                if descriptor.is_real() {
                    return Err(format!(
                        "{name} requires a packed file descriptor in `{scope_path}`"
                    ));
                }
                let function = if name == "$ftell" {
                    IrSysFunc::FileTell(Box::new(descriptor))
                } else {
                    IrSysFunc::FileEof(Box::new(descriptor))
                };
                let (width, signed) = if name == "$ftell" {
                    (64, true)
                } else {
                    (32, true)
                };
                Ok(IrExpr::new(
                    IrExprKind::SysFunc(Box::new(function)),
                    width,
                    signed,
                    None,
                ))
            }
            "$fseek" => {
                let [descriptor, offset, operation] = args.as_slice() else {
                    return Err(format!(
                        "$fseek requires descriptor, offset, and operation in `{scope_path}`"
                    ));
                };
                let descriptor = self.lower_expr(scope_path, *descriptor)?;
                let offset = self.lower_expr(scope_path, *offset)?;
                let operation = self.lower_expr(scope_path, *operation)?;
                if descriptor.is_real() || offset.is_real() || operation.is_real() {
                    return Err(format!(
                        "$fseek requires packed arguments in `{scope_path}`"
                    ));
                }
                Ok(IrExpr::new(
                    IrExprKind::SysFunc(Box::new(IrSysFunc::FileSeek {
                        descriptor: Box::new(descriptor),
                        offset: Box::new(offset),
                        operation: Box::new(operation),
                    })),
                    32,
                    true,
                    None,
                ))
            }
            "$ferror" => {
                let [descriptor, message] = args.as_slice() else {
                    return Err(format!(
                        "$ferror requires a descriptor and a message variable in `{scope_path}`"
                    ));
                };
                let descriptor = self.lower_expr(scope_path, *descriptor)?;
                if descriptor.is_real() {
                    return Err(format!(
                        "$ferror requires a packed file descriptor in `{scope_path}`"
                    ));
                }
                let message = self.file_input_actual(*message)?;
                let target = if self.is_string_expr(scope_path, message) {
                    self.ensure_string_actual_writable(scope_path, message)?;
                    IrFileInputTarget::String {
                        address: self.lower_string_actual_address(scope_path, message)?,
                    }
                } else {
                    // A descriptor that is not open leaves the destination
                    // unchanged, so a staged store has no value to write back.
                    match self.lower_scan_destination(
                        scope_path,
                        message,
                        &format!("{}_0", call.0),
                        false,
                    )? {
                        (target, None) if !matches!(target, IrFileInputTarget::Real { .. }) => {
                            target
                        }
                        _ => {
                            return Err(format!(
                                "$ferror writes its message to a packed or string variable, not to this expression, in `{scope_path}`"
                            ))
                        }
                    }
                };
                Ok(IrExpr::new(
                    IrExprKind::SysFunc(Box::new(IrSysFunc::FileInput(IrFileInput::Error {
                        descriptor: Box::new(descriptor),
                        target,
                    }))),
                    32,
                    true,
                    None,
                ))
            }
            "$fgetc" => {
                let [descriptor] = args.as_slice() else {
                    return Err(format!(
                        "$fgetc requires exactly one file descriptor in `{scope_path}`"
                    ));
                };
                let descriptor = self.lower_expr(scope_path, *descriptor)?;
                if descriptor.is_real() {
                    return Err(format!(
                        "$fgetc requires a packed file descriptor in `{scope_path}`"
                    ));
                }
                Ok(IrExpr::new(
                    IrExprKind::SysFunc(Box::new(IrSysFunc::FileInput(IrFileInput::Getc {
                        descriptor: Box::new(descriptor),
                    }))),
                    32,
                    true,
                    None,
                ))
            }
            "$ungetc" => {
                let [character, descriptor] = args.as_slice() else {
                    return Err(format!(
                        "$ungetc requires a character and file descriptor in `{scope_path}`"
                    ));
                };
                let character = self.lower_expr(scope_path, *character)?;
                let descriptor = self.lower_expr(scope_path, *descriptor)?;
                if character.is_real() || descriptor.is_real() {
                    return Err(format!(
                        "$ungetc requires packed arguments in `{scope_path}`"
                    ));
                }
                Ok(IrExpr::new(
                    IrExprKind::SysFunc(Box::new(IrSysFunc::FileInput(IrFileInput::Ungetc {
                        character: Box::new(character),
                        descriptor: Box::new(descriptor),
                    }))),
                    32,
                    true,
                    None,
                ))
            }
            "$fgets" => {
                let [destination, descriptor] = args.as_slice() else {
                    return Err(format!(
                        "$fgets requires a string destination and file descriptor in `{scope_path}`"
                    ));
                };
                let destination = self.file_input_actual(*destination)?;
                let tag = format!("{}_0", call.0);
                let (target, stage) =
                    self.lower_scan_destination(scope_path, destination, &tag, false)?;
                if matches!(target, IrFileInputTarget::Real { .. }) {
                    return Err(format!(
                        "$fgets destination must be packed or string storage in `{scope_path}`"
                    ));
                }
                let descriptor = self.lower_expr(scope_path, *descriptor)?;
                if descriptor.is_real() {
                    return Err(format!(
                        "$fgets requires a packed file descriptor in `{scope_path}`"
                    ));
                }
                let call = IrExpr::new(
                    IrExprKind::SysFunc(Box::new(IrSysFunc::FileInput(IrFileInput::Gets {
                        descriptor: Box::new(descriptor),
                        target,
                    }))),
                    32,
                    true,
                    None,
                );
                Ok(Self::staged_input_call(
                    call,
                    stage.map(|stage| vec![(0, stage)]).unwrap_or_default(),
                    &tag,
                ))
            }
            "$fscanf" | "$sscanf" => {
                if args.len() < 2 {
                    return Err(if name == "$fscanf" {
                        format!("$fscanf requires a descriptor, format, and optional destinations in `{scope_path}`")
                    } else {
                        format!("$sscanf requires a source string, format, and optional destinations in `{scope_path}`")
                    });
                }
                let descriptor = if name == "$fscanf" {
                    let descriptor = self.lower_expr(scope_path, args[0])?;
                    if descriptor.is_real() {
                        return Err(format!(
                            "$fscanf requires a packed file descriptor in `{scope_path}`"
                        ));
                    }
                    Some(descriptor)
                } else {
                    None
                };
                let source = if name == "$sscanf" {
                    Some(self.lower_scan_text(scope_path, args[0], "$sscanf source")?)
                } else {
                    None
                };
                let format_context = format!("{name} format");
                let format = self.lower_scan_text(scope_path, args[1], &format_context)?;
                let mut targets = Vec::with_capacity(args.len() - 2);
                let mut stages = Vec::new();
                let mut actuals = Vec::with_capacity(args.len() - 2);
                for (ordinal, argument) in args[2..].iter().enumerate() {
                    let actual = self.file_input_actual(*argument)?;
                    let tag = format!("{}_{ordinal}", call.0);
                    // A selector that reads an earlier destination of the
                    // same call names the element chosen by the value that
                    // destination received (S26-D1).
                    let late =
                        self.lhs_selectors_read_lvalue_writes(scope_path, actual, &actuals)?;
                    let (target, stage) =
                        self.lower_scan_destination(scope_path, actual, &tag, late)?;
                    actuals.push(actual);
                    targets.push(target);
                    if let Some(stage) = stage {
                        stages.push((ordinal, stage));
                    }
                }
                let scope = crate::sim::ir::IrScanScope {
                    name: self.format_scope(scope_path, call),
                    time_unit_fs: self.timescale_of_node(call).unit_fs,
                };
                let input = match (descriptor, source) {
                    (Some(descriptor), _) => IrFileInput::ScanFile {
                        descriptor: Box::new(descriptor),
                        format,
                        targets,
                        scope,
                    },
                    (None, Some(source)) => IrFileInput::ScanString {
                        source,
                        format,
                        targets,
                        scope,
                    },
                    (None, None) => unreachable!("scan has a descriptor or a source"),
                };
                let call_value = IrExpr::new(
                    IrExprKind::SysFunc(Box::new(IrSysFunc::FileInput(input))),
                    32,
                    true,
                    None,
                );
                Ok(Self::staged_input_call(
                    call_value,
                    stages,
                    &call.0.to_string(),
                ))
            }
            "$rewind" => {
                // IEEE 1800-2009 21.3.5: `$rewind(fd)` is `$fseek(fd, 0, 0)`.
                let [descriptor] = args.as_slice() else {
                    return Err(format!(
                        "$rewind requires exactly one file descriptor in `{scope_path}`"
                    ));
                };
                let descriptor = self.lower_expr(scope_path, *descriptor)?;
                if descriptor.is_real() {
                    return Err(format!(
                        "$rewind requires a packed file descriptor in `{scope_path}`"
                    ));
                }
                let zero = || {
                    Box::new(super::super::containers::pattern_key_expr(
                        0, 32, true, false,
                    ))
                };
                Ok(IrExpr::new(
                    IrExprKind::SysFunc(Box::new(IrSysFunc::FileSeek {
                        descriptor: Box::new(descriptor),
                        offset: zero(),
                        operation: zero(),
                    })),
                    32,
                    true,
                    None,
                ))
            }
            "$fread" => {
                if !(2..=4).contains(&args.len()) {
                    return Err(format!(
                        "$fread requires destination, descriptor, and optional start/count in `{scope_path}`"
                    ));
                }
                let destination = self.file_input_actual(args[0])?;
                let tag = format!("{}_0", call.0);
                let (target, stage) =
                    self.lower_file_read_destination(scope_path, destination, &tag)?;
                let descriptor = self.lower_expr(scope_path, args[1])?;
                if descriptor.is_real() {
                    return Err(format!(
                        "$fread requires a packed file descriptor in `{scope_path}`"
                    ));
                }
                let start = match args.get(2).copied() {
                    Some(node) if matches!(self.kind(node), NodeKind::Expr(ExprKind::Other)) => {
                        None
                    }
                    Some(node) => Some(self.lower_expr(scope_path, node)?),
                    None => None,
                };
                let count = args
                    .get(3)
                    .map(|node| self.lower_expr(scope_path, *node))
                    .transpose()?;
                for value in start.iter().chain(count.iter()) {
                    if value.is_real() {
                        return Err(format!(
                            "$fread start/count must be packed expressions in `{scope_path}`"
                        ));
                    }
                }
                // Both source editions allow start/count for a packed target
                // but ignore their values. The owned emitter already releases
                // these argument temporaries without applying memory bounds.
                let call = IrExpr::new(
                    IrExprKind::SysFunc(Box::new(IrSysFunc::FileInput(IrFileInput::Read {
                        descriptor: Box::new(descriptor),
                        target,
                        start: start.map(Box::new),
                        count: count.map(Box::new),
                    }))),
                    32,
                    true,
                    None,
                );
                Ok(Self::staged_input_call(
                    call,
                    stage.map(|stage| vec![(0, stage)]).unwrap_or_default(),
                    &tag,
                ))
            }
            "$dimensions" | "$unpacked_dimensions" => {
                let [arg] = args.as_slice() else {
                    return Err(format!(
                        "{name} requires exactly one argument in `{scope_path}`"
                    ));
                };
                let descriptor = self.query_descriptor(*arg).ok_or_else(|| {
                    format!("{name} argument has no owned type metadata in `{scope_path}`")
                })?;
                let count = if name == "$dimensions" {
                    Self::query_dimensions_for(descriptor).len()
                } else {
                    usize::try_from(Self::query_unpacked_dimensions_for(descriptor))
                        .unwrap_or(usize::MAX)
                };
                Ok(Self::query_integer(i128::try_from(count).map_err(
                    |_| format!("{name} dimension count is too large in `{scope_path}`"),
                )?))
            }
            "$isunbounded" => {
                let [arg] = args.as_slice() else {
                    return Err(format!(
                        "$isunbounded requires exactly one argument in `{scope_path}`"
                    ));
                };
                let target = match self.kind(*arg) {
                    NodeKind::Expr(ExprKind::Ref {
                        target: Some(target),
                    }) => *target,
                    _ => *arg,
                };
                let target_kind = self.kind(target);
                let is_unbounded = matches!(target_kind, NodeKind::Expr(ExprKind::Unbounded))
                    || matches!(target_kind, NodeKind::Param { value: None, .. })
                    || matches!(
                        target_kind,
                        NodeKind::Param { ty, .. }
                            if ty.kind == "unbounded"
                                || ty.type_name.as_deref() == Some("$")
                    )
                    || self.query_descriptor(target).is_some_and(|descriptor| {
                        descriptor.info.kind == "unbounded"
                            || descriptor.name == "$"
                            || descriptor.name.contains("unbounded")
                    });
                // IEEE 1800-2009 20.6.3 takes a constant_expression: an
                // elaborated parameter or literal is legal and reports
                // false unless it denotes `$`; a runtime variable is not.
                let is_constant = matches!(
                    target_kind,
                    NodeKind::Param { .. }
                        | NodeKind::Expr(ExprKind::Constant { .. })
                        | NodeKind::Expr(ExprKind::Unbounded)
                );
                if !is_constant {
                    return Err(format!(
                        "$isunbounded requires a constant parameter or unbounded literal in `{scope_path}`"
                    ));
                }
                Ok(IrExpr::new(
                    IrExprKind::Const(IrConst {
                        bits: vec![u64::from(is_unbounded)],
                        x: vec![0],
                        z: vec![0],
                        width: 1,
                        signed: false,
                        real: None,
                        fill: None,
                    }),
                    1,
                    false,
                    None,
                ))
            }
            "$left" | "$right" | "$low" | "$high" | "$increment" | "$size" => {
                self.lower_array_query(scope_path, name, &args)
            }
            "$realtime" => Ok(IrExpr::new(
                IrExprKind::SysFunc(Box::new(IrSysFunc::Realtime {
                    precision_fs: self.design_precision_fs,
                    unit_fs: self.timescale_of_node(call).unit_fs,
                })),
                0,
                true,
                None,
            )),
            "$rtoi" | "$itor" | "$realtobits" | "$bitstoreal" | "$shortrealtobits"
            | "$bitstoshortreal" => {
                let [arg] = args.as_slice() else {
                    return Err(format!(
                        "{name} requires exactly one argument in `{scope_path}`"
                    ));
                };
                let arg = self.lower_expr(scope_path, *arg)?;
                match name {
                    "$rtoi" => Ok(IrExpr::new(
                        IrExprKind::SysFunc(Box::new(IrSysFunc::Rtoi(Box::new(arg)))),
                        32,
                        true,
                        None,
                    )),
                    "$itor" => {
                        if arg.is_real() {
                            return Ok(arg);
                        }
                        Ok(IrExpr::new(
                            IrExprKind::SysFunc(Box::new(IrSysFunc::Itor(Box::new(arg)))),
                            0,
                            true,
                            None,
                        ))
                    }
                    "$realtobits" => Ok(IrExpr::new(
                        IrExprKind::SysFunc(Box::new(IrSysFunc::RealToBits(Box::new(arg)))),
                        64,
                        false,
                        None,
                    )),
                    "$bitstoreal" => {
                        if arg.is_real() || arg.width != 64 {
                            return Err(format!(
                                "$bitstoreal requires an exactly 64-bit packed argument in `{scope_path}`"
                            ));
                        }
                        Ok(IrExpr::new(
                            IrExprKind::SysFunc(Box::new(IrSysFunc::BitsToReal(Box::new(arg)))),
                            0,
                            true,
                            None,
                        ))
                    }
                    "$shortrealtobits" => Ok(IrExpr::new(
                        IrExprKind::SysFunc(Box::new(IrSysFunc::ShortRealToBits(Box::new(arg)))),
                        32,
                        false,
                        None,
                    )),
                    _ => {
                        if arg.is_real() || arg.width != 32 {
                            return Err(format!(
                                "$bitstoshortreal requires an exactly 32-bit packed argument in `{scope_path}`"
                            ));
                        }
                        Ok(IrExpr::new(
                            IrExprKind::SysFunc(Box::new(IrSysFunc::BitsToShortReal(Box::new(
                                arg,
                            )))),
                            0,
                            true,
                            None,
                        ))
                    }
                }
            }
            "$countones" | "$onehot" | "$onehot0" | "$isunknown" => {
                let [arg] = args.as_slice() else {
                    return Err(format!(
                        "{name} requires exactly one argument in `{scope_path}`"
                    ));
                };
                let arg = self.lower_expr(scope_path, *arg)?;
                if arg.is_real() {
                    return Err(format!(
                        "{name} requires a packed integral argument in `{scope_path}`"
                    ));
                }
                let kind = match name {
                    "$countones" => IrBitQuery::CountOnes,
                    "$onehot" => IrBitQuery::OneHot,
                    "$onehot0" => IrBitQuery::OneHot0,
                    _ => IrBitQuery::IsUnknown,
                };
                let (width, signed) = kind.result_type();
                Ok(IrExpr::new(
                    IrExprKind::SysFunc(Box::new(IrSysFunc::BitQuery {
                        kind,
                        arg: Box::new(arg),
                    })),
                    width,
                    signed,
                    None,
                ))
            }
            "$clog2" => {
                let a = args
                    .first()
                    .copied()
                    .ok_or_else(|| format!("$clog2 without argument in `{scope_path}`"))?;
                let a = self.lower_expr(scope_path, a)?;
                if a.is_real() {
                    return Err(format!(
                        "clog2 on real value in `{scope_path}` is not supported"
                    ));
                }
                Ok(IrExpr::new(
                    IrExprKind::SysFunc(Box::new(IrSysFunc::Clog2(Box::new(a)))),
                    32,
                    false,
                    None,
                ))
            }
            "$time" | "$stime" => {
                // Both functions return the current time in the CALLING
                // module's unit; `$stime` is the 32-bit form. `llg_time()` is
                // in design-precision ticks (1 tick = design_precision_fs
                // fs), so now_fs = now * P.
                let unit_fs = self.timescale_of_node(call).unit_fs;
                let kind = if name == "$stime" {
                    IrTimeKind::STime
                } else {
                    IrTimeKind::Time
                };
                let width = kind.width();
                Ok(IrExpr::new(
                    IrExprKind::SysFunc(Box::new(IrSysFunc::Time {
                        precision_fs: self.design_precision_fs,
                        unit_fs,
                        kind,
                    })),
                    width,
                    false,
                    None,
                ))
            }
            "$bits" => {
                let a = args
                    .first()
                    .copied()
                    .ok_or_else(|| format!("$bits without argument in `{scope_path}`"))?;
                self.check_bits_calls(scope_path, a)?;
                if let Some(descriptor) = self.query_descriptor(a).cloned() {
                    if let Some(width) = descriptor.fixed_size_bits() {
                        return Ok(Self::query_integer(i128::from(width)));
                    }
                    // A real is a 64-bit and a shortreal a 32-bit value
                    // (IEEE 1800-2009 6.12); an untyped parameter takes this
                    // shape from a real override.
                    if let TypeShape::Real { shortreal } = descriptor.shape {
                        return Ok(Self::query_integer(if shortreal { 32 } else { 64 }));
                    }
                    if let Some(container) = self.container_of(a) {
                        let element_width = match &self.model.containers[container.ir].element {
                            crate::sim::ir::IrContainerElement::Packed { width, .. } => *width,
                            _ => {
                                return Err(format!(
                                    "$bits on a non-packed container is not supported in `{scope_path}`"
                                ))
                            }
                        };
                        let size = IrExpr::new(
                            IrExprKind::Container(Box::new(IrContainerExpr::Size(container.ir))),
                            32,
                            true,
                            None,
                        );
                        return Ok(IrExpr::new(
                            IrExprKind::Bin {
                                op: IrBinOp::Mul,
                                a: Box::new(size),
                                b: Box::new(Self::query_integer(i128::from(element_width))),
                            },
                            32,
                            true,
                            None,
                        ));
                    }
                    if descriptor.shape == TypeShape::String && self.is_string_expr(scope_path, a) {
                        let typename = matches!(
                            self.kind(a),
                            NodeKind::SysCall { name } if name == "$typename"
                        );
                        if !typename && !self.side_effect_free(a) {
                            return Err(self.locate_error(
                                a,
                                format!(
                                    "$bits of a string expression with a call or side effect is not supported in `{scope_path}`"
                                ),
                            ));
                        }
                        let len = IrExpr::new(
                            IrExprKind::ObjectQuery(Box::new(IrObjectQuery::StringLen(
                                self.lower_string(scope_path, a)?,
                            ))),
                            32,
                            true,
                            None,
                        );
                        return Ok(IrExpr::new(
                            IrExprKind::Bin {
                                op: IrBinOp::Mul,
                                a: Box::new(len),
                                b: Box::new(Self::query_integer(8)),
                            },
                            32,
                            true,
                            None,
                        ));
                    }
                }
                let a = self.lower_expr(scope_path, a)?;
                if a.is_real() {
                    return Err(format!(
                        "bits on real value in `{scope_path}` is not supported"
                    ));
                }
                Ok(IrExpr::new(
                    IrExprKind::SysFunc(Box::new(IrSysFunc::Bits(Box::new(a)))),
                    32,
                    true,
                    None,
                ))
            }
            "$signed" | "$unsigned" => {
                let a = args
                    .first()
                    .copied()
                    .ok_or_else(|| format!("{name} without argument in `{scope_path}`"))?;
                let a = self.lower_expr(scope_path, a)?;
                if a.is_real() {
                    return Err(format!(
                        "{name} on real value in `{scope_path}` is not supported"
                    ));
                }
                let s = name == "$signed";
                let w = a.width;
                Ok(IrExpr::resize_to(a, w, s))
            }
            _ if name.starts_with('$') => {
                let (width, signed) = match self.query_descriptor(call) {
                    Some(descriptor) => match descriptor.shape {
                        TypeShape::Real { .. } => (0, true),
                        TypeShape::PackedAtom { .. } | TypeShape::Aggregate(_) => {
                            let width = descriptor.fixed_size_bits().ok_or_else(|| {
                                format!(
                                    "VPI system function `{name}` has an unsupported non-packed result in `{scope_path}`"
                                )
                            })?;
                            let width = u32::try_from(width).map_err(|_| {
                                format!(
                                    "VPI system function `{name}` result is wider than 32 bits in `{scope_path}`"
                                )
                            })?;
                            if width == 0 || width > LLG_MAX_WIDTH {
                                return Err(format!(
                                    "VPI system function `{name}` result width {width} is outside the supported range in `{scope_path}`"
                                ));
                            }
                            (width, descriptor.info.signed)
                        }
                        _ => {
                            return Err(format!(
                                "system function `{name}` has an unsupported result type in `{scope_path}`"
                            ));
                        }
                    },
                    // Slang does not always attach a descriptor to an
                    // unregistered system call. VPI's default integer result
                    // remains useful until the plugin's sizetf is consulted.
                    None => (32, true),
                };
                let arg_nodes = args;
                let mut args = Vec::with_capacity(arg_nodes.len());
                for arg in &arg_nodes {
                    let value = self.lower_vpi_argument(scope_path, name, "function", *arg)?;
                    args.push(value);
                }
                if let Some((index, _)) = args
                    .iter()
                    .enumerate()
                    .find(|(_, arg)| arg.width > LLG_MAX_WIDTH)
                {
                    return Err(format!(
                        "VPI system function `{name}` argument {index} exceeds the supported width in `{scope_path}`"
                    ));
                }
                let site = self.push_vpi_compile_call(name, call, &arg_nodes, &args);
                Ok(IrExpr::new(
                    IrExprKind::SysFunc(Box::new(IrSysFunc::VpiCall {
                        site,
                        name: name.to_owned(),
                        args,
                    })),
                    width,
                    signed,
                    None,
                ))
            }
            _ => Err(format!(
                "unsupported system function {name} in `{scope_path}`"
            )),
        }
    }

    /// The located rejection of a clock-resolution function used as a value
    /// (see `clock_resolution_reference`).
    pub(in super::super) fn clock_resolution_misuse(
        &self,
        call: NodeId,
        name: &str,
    ) -> Option<String> {
        let reference = clock_resolution_reference(name)?;
        Some(crate::sim::codegen::error::located(
            &self.source_location(call),
            format!(
                "`{name}` ({reference}) is supported only as a concurrent assertion or sampled-value clocking event{}, not in this position",
                if name == "$inferred_disable" {
                    " or `disable iff` condition"
                } else {
                    ""
                }
            ),
        ))
    }

    /// Whether system call `call` is a function: the frontend gives it a
    /// result type other than `void`. A task call has none.
    pub(in super::super) fn is_system_function_call(&self, call: NodeId) -> bool {
        self.db.type_descriptor(call).is_some_and(
            |descriptor| !matches!(&descriptor.shape, TypeShape::Opaque { kind } if kind == "Void"),
        )
    }

    /// Lower one output argument of an IEEE stochastic queue task. The C ABI
    /// receives a direct `sv4_t*`, so only whole packed storage is admitted;
    /// selected aliases and real values remain explicit unsupported lowering
    /// diagnostics rather than silently writing a temporary.
    pub(in super::super) fn lower_stochastic_output(
        &mut self,
        path: &str,
        node: NodeId,
        label: &str,
    ) -> Result<IrLhs, String> {
        // Slang wraps output actuals in an assignment conversion whose first
        // operand is the caller's storage (the second is a frontend-only
        // converted placeholder). Match ordinary output-formal binding and
        // lower the actual itself as the direct runtime destination.
        let original = node;
        let (task, argument) = label.split_once(' ').unwrap_or((label, "output"));
        let unsupported = |cg: &Self| {
            cg.legacy_unsupported_at(
                path,
                original,
                &format!("`{task}` {argument} output that is not a whole packed integer variable"),
                LegacyFamily::StochasticQueue,
            )
        };
        let node = match self.kind(node) {
            NodeKind::Expr(ExprKind::Operation { op, operands, .. })
                if *op == Operation::Assignment =>
            {
                operands
                    .first()
                    .copied()
                    .ok_or_else(|| format!("{label} has a malformed output argument in `{path}`"))?
            }
            _ => node,
        };
        let lhs = self.lower_lhs(path, node).map_err(|_| unsupported(self))?;
        match &lhs {
            IrLhs::Whole(index) => {
                let signal = self.model.signal(*index);
                if signal.net_driver.is_some() || !matches!(signal.ty, IrType::Packed { .. }) {
                    return Err(unsupported(self));
                }
            }
            IrLhs::WholeRef { width, .. } if *width != 0 => {}
            IrLhs::WholeRef { .. } => {
                return Err(unsupported(self));
            }
            _ => {
                return Err(unsupported(self));
            }
        }
        Ok(lhs)
    }

    /// Source-located rejection of a legacy construct at `node`; `path` is the
    /// fallback location for nodes without a source position.
    pub(in super::super) fn legacy_unsupported_at(
        &self,
        path: &str,
        node: NodeId,
        construct: &str,
        family: LegacyFamily,
    ) -> String {
        let source = self.node(node);
        let location = match source.file.as_deref() {
            Some(file) if source.line > 0 => format!("{file}:{}:{}", source.line, source.col),
            _ => path.to_owned(),
        };
        legacy_unsupported::diagnostic(&location, construct, family)
    }

    fn legacy_random_kind(name: &str) -> Option<crate::sim::ir::IrRandomFunc> {
        use crate::sim::ir::IrRandomFunc;
        Some(match name {
            "$random" => IrRandomFunc::Random,
            "$dist_uniform" => IrRandomFunc::Uniform,
            "$dist_normal" => IrRandomFunc::Normal,
            "$dist_exponential" => IrRandomFunc::Exponential,
            "$dist_poisson" => IrRandomFunc::Poisson,
            "$dist_chi_square" => IrRandomFunc::ChiSquare,
            "$dist_t" => IrRandomFunc::StudentT,
            "$dist_erlang" => IrRandomFunc::Erlang,
            _ => return None,
        })
    }

    fn lower_legacy_random_expr(
        &mut self,
        scope_path: &str,
        kind: crate::sim::ir::IrRandomFunc,
        args: &[NodeId],
    ) -> Result<IrExpr, String> {
        let (seed_node, parameter_nodes) = if kind == crate::sim::ir::IrRandomFunc::Random {
            match args {
                [] => (None, &[][..]),
                [seed] => (Some(*seed), &[][..]),
                _ => {
                    return Err(format!(
                        "$random accepts zero or one seed argument in `{scope_path}`"
                    ))
                }
            }
        } else {
            let Some((seed, parameters)) = args.split_first() else {
                return Err(format!(
                    "legacy random function requires a writable seed in `{scope_path}`"
                ));
            };
            (Some(*seed), parameters)
        };
        if parameter_nodes.len() != kind.arity() {
            return Err(format!(
                "legacy random function has {} parameter(s), got {} in `{scope_path}`",
                kind.arity(),
                parameter_nodes.len()
            ));
        }

        let seed = seed_node
            .map(|node| {
                // Slang inserts an implicit integral cast when adapting the
                // writable seed actual to the legacy system-function formal.
                // The cast is a value-view node, not storage, so peel it
                // before resolving the actual assignment target.
                let mut node = node;
                loop {
                    match self.kind(node) {
                        NodeKind::Expr(ExprKind::Cast { operand, .. }) => node = *operand,
                        NodeKind::Expr(ExprKind::Operation {
                            op: Operation::Assignment,
                            operands,
                            ..
                        }) if !operands.is_empty() => node = operands[0],
                        _ => break,
                    }
                }
                let lhs = self.lower_lhs(scope_path, node)?;
                // A member of a fixed unpacked aggregate selects from the
                // stream of the aggregate's leaves.
                let writable = match &lhs {
                    IrLhs::PackedSelect { target, steps, .. }
                        if matches!(**target, IrLhs::Stream { .. }) =>
                    {
                        steps.last().map(|step| (step.width, false))
                    }
                    lhs => self
                        .ref_lhs_type(lhs)
                        .map(|(width, _, _, const_ref)| (width, const_ref)),
                };
                let Some((width, const_ref)) = writable else {
                    return Err(format!(
                        "legacy random seed must be an integral variable in `{scope_path}`"
                    ));
                };
                if width == 0 || const_ref {
                    return Err(format!(
                        "legacy random seed must be a writable integral variable in `{scope_path}`"
                    ));
                }
                Ok(Box::new(lhs))
            })
            .transpose()?;
        let mut parameters = Vec::with_capacity(parameter_nodes.len());
        for node in parameter_nodes {
            let parameter = self.lower_expr(scope_path, *node)?;
            if parameter.is_real() {
                return Err(format!(
                    "legacy random parameters must be integral in `{scope_path}`"
                ));
            }
            parameters.push(parameter);
        }
        Ok(IrExpr::new(
            IrExprKind::SysFunc(Box::new(IrSysFunc::LegacyRandom {
                kind,
                seed,
                args: parameters,
            })),
            32,
            true,
            None,
        ))
    }
}
