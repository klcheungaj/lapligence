//! Registration precedes process startup and uses canonical alias dependencies.
use super::*;

pub(super) fn signal_name(model: &IrModel, index: usize) -> String {
    let signal = model.signal(index);
    if signal.net_alias.is_empty() {
        signal.c_name.clone()
    } else {
        format!("llg_net_alias_{index}.visible")
    }
}

pub(in crate::sim::emit_c) fn render(
    model: &IrModel,
    sampled_reads: &SampledReads,
    batches: &super::AssertionBatches,
) -> Result<String, String> {
    let (batch_tables, batch_registrations) = batches.registrations(model);
    // A run-time error a static initializer reported earlier is not a
    // registration failure: the run goes on as after the same error in a
    // process. Registration failures that only mark the run also end it.
    let mut out = format!(
        "{batch_tables}static int32_t llg_model_assertions_init(void) {{\n    const int32_t llg_reported = llg_rt_failed();\n",
    );
    // The Preponed snapshot holds exactly the signals rendered code reads
    // through it (`SampledReads`); every time step copies each of them.
    // Values only: per-slot history belongs to clocking skews, which
    // register their sources separately; keeping it here would grow with
    // simulated time.
    // Each registration sets the pointer through which reads find the image.
    for index in sampled_reads.signals() {
        let signal = model.signal(index);
        let image = crate::sim::emit_c::context::image_name(index);
        if matches!(signal.ty, IrType::Real { .. }) {
            out.push_str(&format!(
                "    {image} = llg_sampled_register_real(&{});\n    if (!{image}) return 0;\n",
                signal.c_name
            ));
        } else {
            out.push_str(&format!(
                "    {image} = llg_sampled_register_value(&{});\n    if (!{image}) return 0;\n",
                signal_name(model, index)
            ));
        }
    }
    // Cell images precede the domains, whose initial values read them.
    for array in model.arrays.iter().filter(|array| array.sampled_image) {
        out.push_str(&format!(
            "    {} = {}({}, {}ULL);\n    if (!{}) return 0;\n",
            array.sampled_image_name(),
            if array.real {
                "llg_sampled_real_cells"
            } else {
                "llg_sampled_cells"
            },
            array.c_name,
            array.total,
            array.sampled_image_name()
        ));
    }
    // Clocks precede the domains sampled on them; identities are IR indices.
    for (index, clock) in model.sampled_clocks().iter().enumerate() {
        let gate = if clock.gate.is_some() {
            sampled_clock_gate_name(index)
        } else {
            "NULL".to_owned()
        };
        match &clock.kind {
            IrSampledClockKind::Edge { signal, posedge } => {
                let edge = if *posedge {
                    "LLG_EV_POSEDGE"
                } else {
                    "LLG_EV_NEGEDGE"
                };
                out.push_str(&format!(
                    "    if (!llg_sampled_clock_register_edge({index}ULL, &{}, {edge}, {gate}, NULL)) return 0;\n",
                    signal_name(model, *signal),
                ));
            }
            IrSampledClockKind::Event => out.push_str(&format!(
                "    if (!llg_sampled_clock_register_event({index}ULL, {gate}, NULL)) return 0;\n"
            )),
        }
    }
    for (index, domain) in model.sampled_domains().iter().enumerate() {
        if domain.history_ticks == 0 {
            continue;
        }
        out.push_str(&format!(
            "    if (!llg_sampled_domain_register({index}ULL, {}ULL, {}, NULL, {}ULL)) return 0;\n",
            domain.clock,
            sampled_domain_callback_name(index),
            domain.history_ticks,
        ));
    }
    // Batches precede their members, whose registrations keep their place.
    out.push_str(&batch_registrations);
    for (index, assertion) in model.assertions().iter().enumerate() {
        if !model.assertion_evaluated(index) {
            continue;
        }
        if let Some((batch, member)) = batches.member(index) {
            out.push_str(&batched(model, assertion, batch, member));
            continue;
        }
        let clock = signal_name(model, assertion.clock_signal());
        let disable = assertion
            .disable_signal()
            .map(|signal| format!("&{}", signal_name(model, signal)))
            .unwrap_or_else(|| "NULL".to_owned());
        let antecedent = assertion
            .antecedent()
            .map(|_| assertion_predicate_name(index, "antecedent"))
            .unwrap_or_else(|| "NULL".to_owned());
        let abort_condition = assertion
            .abort_condition()
            .map(|_| assertion_predicate_name(index, "abort"))
            .unwrap_or_else(|| "NULL".to_owned());
        let pass_desc = assertion
            .pass_action()
            .map(|action| format!("&{action}_desc"))
            .unwrap_or_else(|| "NULL".to_owned());
        let fail_desc = assertion
            .fail_action()
            .map(|action| format!("&{action}_desc"))
            .unwrap_or_else(|| "NULL".to_owned());
        let kind = kind_name(assertion);
        let edge = if assertion.posedge() {
            "LLG_EV_POSEDGE"
        } else {
            "LLG_EV_NEGEDGE"
        };
        if assertion.property().is_some() {
            out.push_str(&format!(
                "    if (!llg_assertion_register_property(&{}, {}, {}, &{}, {}, {}, NULL, {}, {}ULL, {}, {}, {})) return 0;\n",
                clock,
                edge,
                disable,
                super::property::program_name(index),
                pass_desc,
                fail_desc,
                kind,
                assertion.identity(),
                c_string_literal(assertion.label()),
                c_string_literal(assertion.location()),
                c_string_literal(assertion.scope()),
            ));
        } else if assertion.consequent_sequence().is_some() {
            let antecedent = assertion
                .antecedent_sequence()
                .map(|_| format!("&{}", assertion_sequence_name(index, "antecedent")))
                .unwrap_or_else(|| "NULL".to_owned());
            let consequent = format!("&{}", assertion_sequence_name(index, "consequent"));
            if assertion.abort_condition().is_some() {
                out.push_str(&format!(
                    "    if (!llg_assertion_register_sequence_control(&{}, {}, {}, {}, {}, {}, {}, {}, NULL, {}, {}, {}, {}, {}ULL, {}, {}, {})) return 0;\n",
                    clock,
                    edge,
                    disable,
                    antecedent,
                    consequent,
                    abort_condition,
                    pass_desc,
                    fail_desc,
                    kind,
                    assertion.overlapped() as u8,
                    assertion.abort_reject() as u8,
                    assertion.abort_sync() as u8,
                    assertion.identity(),
                    c_string_literal(assertion.label()),
                    c_string_literal(assertion.location()),
                    c_string_literal(assertion.scope()),
                ));
            } else {
                out.push_str(&format!(
                    "    if (!llg_assertion_register_sequence(&{}, {}, {}, {}, {}, {}, {}, NULL, {}, {}, {}ULL, {}, {}, {})) return 0;\n",
                    clock,
                    edge,
                    disable,
                    antecedent,
                    consequent,
                    pass_desc,
                    fail_desc,
                    kind,
                    assertion.overlapped() as u8,
                    assertion.identity(),
                    c_string_literal(assertion.label()),
                    c_string_literal(assertion.location()),
                    c_string_literal(assertion.scope()),
                ));
            }
        } else {
            if assertion.consequent().is_none() {
                return Err(crate::sim::located::locate_at(
                    assertion.location(),
                    format!("assertion {index} has no consequent"),
                ));
            }
            let consequent = assertion_predicate_name(index, "consequent");
            if assertion.abort_condition().is_some() {
                out.push_str(&format!(
                    "    if (!llg_assertion_register_control(&{}, {}, {}, {}, {}, {}, {}, {}, NULL, {}, {}, {}, {}, {}ULL, {}, {}, {})) return 0;\n",
                    clock,
                    edge,
                    disable,
                    antecedent,
                    consequent,
                    abort_condition,
                    pass_desc,
                    fail_desc,
                    kind,
                    assertion.overlapped() as u8,
                    assertion.abort_reject() as u8,
                    assertion.abort_sync() as u8,
                    assertion.identity(),
                    c_string_literal(assertion.label()),
                    c_string_literal(assertion.location()),
                    c_string_literal(assertion.scope()),
                ));
            } else {
                out.push_str(&format!(
                    "    if (!llg_assertion_register(&{}, {}, {}, {}, {}, {}, {}, NULL, {}, {}, {}ULL, {}, {}, {})) return 0;\n",
                    clock,
                    edge,
                    disable,
                    antecedent,
                    consequent,
                    pass_desc,
                    fail_desc,
                    kind,
                    assertion.overlapped() as u8,
                    assertion.identity(),
                    c_string_literal(assertion.label()),
                    c_string_literal(assertion.location()),
                    c_string_literal(assertion.scope()),
                ));
            }
        }
        if let Some(clock) = assertion.clock_gate() {
            out.push_str(&format!(
                "    if (!llg_assertion_gate_clock({}ULL, {})) return 0;\n",
                assertion.identity(),
                sampled_clock_gate_name(clock),
            ));
        }
        if let Some(future) = assertion.future() {
            let capture = if future.slots() == 0 {
                "NULL".to_owned()
            } else {
                super::assertion_capture_name(index)
            };
            out.push_str(&format!(
                "    if (!llg_assertion_future({}ULL, {}ULL, {}u, {capture})) return 0;\n",
                assertion.identity(),
                future.clock(),
                future.slots(),
            ));
        }
        if let Some(endpoint) = assertion.endpoint() {
            let clocks = endpoint.matched_clocks();
            let (clock_list, edge_list) = if clocks.is_empty() {
                ("NULL".to_owned(), "NULL".to_owned())
            } else {
                let signals = clocks
                    .iter()
                    .map(|(signal, _)| format!("&{}", signal_name(model, *signal)))
                    .collect::<Vec<_>>()
                    .join(", ");
                let edges = clocks
                    .iter()
                    .map(|(_, posedge)| {
                        if *posedge {
                            "LLG_EV_POSEDGE"
                        } else {
                            "LLG_EV_NEGEDGE"
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                (
                    format!("(sv4_t* const[]){{ {signals} }}"),
                    format!("(const int32_t[]){{ {edges} }}"),
                )
            };
            out.push_str(&format!(
                "    if (!llg_assertion_endpoint({}ULL, {}u, &{}, {}u, {clock_list}, {edge_list})) return 0;\n",
                assertion.identity(),
                endpoint.index(),
                model.event(endpoint.event()).c_name(),
                clocks.len(),
            ));
        }
        if assertion.single_attempt() {
            out.push_str(&format!(
                "    if (!llg_assertion_single_attempt({}ULL)) return 0;\n",
                assertion.identity(),
            ));
        }
        if let Some(index) = assertion.procedural() {
            out.push_str(&format!(
                "    if (!llg_assertion_procedural({}ULL, {index}u)) return 0;\n",
                assertion.identity(),
            ));
        }
    }
    // Free checker variable sets name assumes registered above.
    for set in model.free_sets() {
        let assumes = if set.assumes().is_empty() {
            "NULL".to_owned()
        } else {
            format!(
                "(const uint64_t[]){{ {} }}",
                set.assumes()
                    .iter()
                    .map(|identity| format!("{identity}ULL"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        out.push_str(&format!(
            "    if (!llg_checker_free_set({}, {assumes}, {}u, {})) return 0;\n",
            set.solve(),
            set.assumes().len(),
            c_string_literal(set.label()),
        ));
    }
    out.push_str("    return llg_reported || !llg_rt_failed();\n}\n\n");
    Ok(out)
}

fn kind_name(assertion: &IrAssertion) -> &'static str {
    match assertion.kind() {
        IrConcurrentAssertionKind::Assert => "LLG_ASSERTION_ASSERT",
        IrConcurrentAssertionKind::Assume => "LLG_ASSERTION_ASSUME",
        IrConcurrentAssertionKind::Cover => "LLG_ASSERTION_COVER",
        // A predicate-registered sequence has at most one match per
        // attempt, so only the sequence engine needs the match count.
        IrConcurrentAssertionKind::CoverSequence if assertion.consequent_sequence().is_some() => {
            "LLG_ASSERTION_COVER_SEQUENCE"
        }
        IrConcurrentAssertionKind::CoverSequence => "LLG_ASSERTION_COVER",
        IrConcurrentAssertionKind::Expect => "LLG_ASSERTION_EXPECT",
    }
}

/// The registration of a batch member: its clock is its batch's.
fn batched(model: &IrModel, assertion: &IrAssertion, batch: u32, member: u32) -> String {
    let disable = assertion
        .disable_signal()
        .map(|signal| format!("&{}", signal_name(model, signal)))
        .unwrap_or_else(|| "NULL".to_owned());
    let fail_desc = assertion
        .fail_action()
        .map(|action| format!("&{action}_desc"))
        .unwrap_or_else(|| "NULL".to_owned());
    format!(
        "    if (!llg_assertion_register_batched({batch}u, {member}u, {disable}, {}, {fail_desc}, {}, {}, {}ULL, {}, {}, {})) return 0;\n",
        assertion.antecedent().is_some() as u8,
        kind_name(assertion),
        assertion.overlapped() as u8,
        assertion.identity(),
        c_string_literal(assertion.label()),
        c_string_literal(assertion.location()),
        c_string_literal(assertion.scope()),
    )
}
