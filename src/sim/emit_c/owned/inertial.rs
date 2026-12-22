//! Inertial drivers retain their own snapshots; generated operands are borrowed.
use super::stores::Selection;
use super::*;

impl Frame<'_, '_> {
    /// The `rise, fall, turn_off` arguments of one scheduling call.
    fn inertial_delays(&mut self, delay: &IrInertialDelay) -> Result<String, String> {
        Ok(match delay {
            IrInertialDelay::Constant(delay) => format!(
                "{}ULL, {}ULL, {}ULL",
                delay.rise, delay.fall, delay.turn_off
            ),
            IrInertialDelay::Annotated(slot) => {
                let base = 3 * *slot;
                format!(
                    "llg_sdf_gate_delays[{base}], llg_sdf_gate_delays[{}], llg_sdf_gate_delays[{}]",
                    base + 1,
                    base + 2
                )
            }
            // Runtime values are evaluated each time the site schedules.
            IrInertialDelay::Runtime(delay) => {
                let rise = self.delay(&delay.rise)?;
                let fall = match &delay.fall {
                    Some(fall) => self.delay(fall)?,
                    None => rise.clone(),
                };
                let turn_off = match (&delay.turn_off, &delay.fall) {
                    (Some(turn_off), _) => self.delay(turn_off)?,
                    (None, Some(_)) => format!("({rise} < {fall} ? {rise} : {fall})"),
                    (None, None) => rise.clone(),
                };
                match delay.writable {
                    // A VPI application may have written the delays in use.
                    Some(slot) => {
                        let delays = self.declare(
                            "const uint64_t*",
                            "gate_delays",
                            format!(
                                "llg_gate_delays_refresh(&llg_sdf_gate_delays[{}], {rise}, \
                                 {fall}, {turn_off})",
                                3 * slot
                            ),
                        );
                        format!("{delays}[0], {delays}[1], {delays}[2]")
                    }
                    None => format!("{rise}, {fall}, {turn_off}"),
                }
            }
        })
    }

    /// One inertial driver of the two slots of a delayed enable gate. The
    /// handle is per site: a gate output is one fixed net selection.
    pub(super) fn inertial_enable(
        &mut self,
        enable: &crate::sim::ir::IrInertialEnable,
    ) -> Result<(), String> {
        let zero = self.expression(&enable.zero_rhs)?;
        let one = self.expression(&enable.one_rhs)?;
        let zero_target = self.target(&enable.zero_lhs)?;
        let one_target = self.target(&enable.one_lhs)?;
        let (Some((net, zero_slot)), Some((_, one_slot))) =
            (zero_target.net.clone(), one_target.net.clone())
        else {
            return Err("delayed enable gate requires net driver slots".to_owned());
        };
        let zero = self.convert(zero, zero_target.width, false, false, false);
        let one = self.convert(one, one_target.width, false, false, false);
        let delays = self.inertial_delays(&enable.delay)?;
        let storage_width = zero_target.binding.width;
        let (plan, reverse) = match &zero_target.selection {
            Some(selection) => self.selection_plan(selection, storage_width),
            None => {
                let plan = self.pooled_plan(
                    "sv4_select_plan_part_to",
                    format!("{storage_width}, {}LL, 0LL", storage_width - 1),
                );
                (format!("&{plan}"), false)
            }
        };
        let handle = self.site_static("llg_inertial_t*", "inertial", None);
        self.line(format!(
            "llg_inertial_enable_net(&{handle}, &{net}, {zero_slot}, {one_slot}, {}, {}, {plan}, {}, {delays});",
            zero.code,
            one.code,
            u8::from(reverse)
        ));
        self.discard(one);
        self.discard(zero);
        self.release_target(one_target);
        self.release_target(zero_target);
        Ok(())
    }

    pub(super) fn inertial_assign(
        &mut self,
        lhs: &IrLhs,
        rhs: &IrExpr,
        delay: &IrInertialDelay,
    ) -> Result<(), String> {
        if !matches!(
            lhs,
            IrLhs::Whole(_)
                | IrLhs::Bit(..)
                | IrLhs::Part(..)
                | IrLhs::IdxPart(..)
                | IrLhs::ArrayElem { .. }
        ) {
            return Err("inertial update requires a persistent packed target".to_owned());
        }
        let value = self.expression(rhs)?;
        let target = self.target(lhs)?;
        if target.binding.width == 0 {
            return Err("inertial update requires a packed target".to_owned());
        }
        let value = self.convert(
            value,
            target.width,
            target.signed,
            target.binding.two_state,
            false,
        );
        // One handle per source site AND array element. Selecting a new element
        // must not cancel a pending update to the previously selected element.
        let handle = if let IrLhs::ArrayElem { arr, .. } = lhs {
            let array = self.ctx.model.array(*arr);
            if array.sparse() {
                let driver = self.site_static("const char", "inertial", None);
                format!(
                    "llg_fixed_array_inertial({}, &{driver})",
                    target.binding.address
                )
            } else {
                let total = array.total;
                let c_name = array.c_name.clone();
                let driver = self.site_static("llg_inertial_t*", "inertial", Some(total));
                format!("&{driver}[{} - {c_name}]", target.binding.address)
            }
        } else {
            let driver = self.site_static("llg_inertial_t*", "inertial", None);
            format!("&{driver}")
        };
        let delays = self.inertial_delays(delay)?;
        self.line(format!("if ({}) {{", target.valid));
        let part = match (&target.selection, &target.net) {
            (Some(selection @ Selection::Part(left, right)), Some(net))
                if left >= right
                    && *right >= 0
                    && u64::try_from(*left)
                        .is_ok_and(|left| left < u64::from(target.binding.width)) =>
            {
                Some((selection, net))
            }
            _ => None,
        };
        if let Some((selection, (net, slot))) = part {
            // A constant part of a net slot (a narrow contribution to a wider
            // shared group): the record keeps only those bits.
            let (plan, reverse) = self.selection_plan(selection, target.binding.width);
            self.line(format!(
                "llg_inertial_part_net({handle}, &{net}, {slot}, {}, {plan}, {}, {delays});",
                value.code,
                u8::from(reverse)
            ));
        } else if let Some(selection) = &target.selection {
            let updated = self.value(
                format!("sv4_clone({})", target.binding.address),
                target.binding.width,
                target.binding.signed,
            );
            let mask = self.value(
                format!("sv4_zero({}, 0)", target.binding.width),
                target.binding.width,
                false,
            );
            let ones = self.value(
                format!("sv4_fill(1, {}, 0)", target.width),
                target.width,
                false,
            );
            self.set_selected(selection, &updated.code, &value.code);
            self.set_selected(selection, &mask.code, &ones.code);
            self.line(if let Some((net, slot)) = &target.net {
                format!(
                    "llg_inertial_selected_net({handle}, &{net}, {slot}, {}, {}, {delays});",
                    updated.code, mask.code
                )
            } else {
                format!(
                    "llg_inertial_selected_assign({handle}, {}, {}, {}, {delays});",
                    target.binding.address, updated.code, mask.code
                )
            });
            self.discard(ones);
            self.discard(mask);
            self.discard(updated);
        } else {
            self.line(if let Some((net, slot)) = &target.net {
                format!(
                    "llg_inertial_net({handle}, &{net}, {slot}, {}, {delays});",
                    value.code
                )
            } else {
                format!(
                    "llg_inertial_assign({handle}, {}, {}, {delays});",
                    target.binding.address, value.code
                )
            });
        }
        self.line("}");
        self.discard(value);
        self.release_target(target);
        Ok(())
    }

    /// Store a runtime-valued net delay in the net's propagation fields;
    /// the net's later value changes use it.
    pub(super) fn set_net_delay(
        &mut self,
        group: usize,
        delay: &IrRuntimeTransitionDelay,
    ) -> Result<(), String> {
        let rise = self.delay(&delay.rise)?;
        let fall = match &delay.fall {
            Some(fall) => self.delay(fall)?,
            None => rise.clone(),
        };
        let turn_off = match (&delay.turn_off, &delay.fall) {
            (Some(turn_off), _) => self.delay(turn_off)?,
            (None, Some(_)) => format!("({rise} < {fall} ? {rise} : {fall})"),
            (None, None) => rise.clone(),
        };
        let net = self.ctx.model.net_group(group);
        let (name, starts_unknown) = (net.c_name.clone(), net.starts_unknown);
        self.line(format!("{name}.propagation_rise = {rise};"));
        self.line(format!("{name}.propagation_fall = {fall};"));
        self.line(format!("{name}.propagation_turn_off = {turn_off};"));
        // The first store lets the X start propagate (S2-D10); a later one
        // finds the net settled or pending, which a resolution keeps.
        if starts_unknown {
            self.line(format!("llg_net_resolve(&{name});"));
        }
        Ok(())
    }
}
