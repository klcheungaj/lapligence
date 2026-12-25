//! File-based acceptance tests for H20/H22/H23/H24/H25/H26 concurrent
//! assertion sampling, sequence/property composition, clock/control flow,
//! assertion controls, and attempt
//! scheduling. Each fixture is run through both optimizer modes.

use crate::{sim_cli, sim_harness};
use std::process::Command;
use std::time::Duration;

#[test]
fn concurrent_assertions_sample_before_nba_updates() {
    sim_cli::run_case(
        "concurrent_assertions",
        "sampling_nba",
        "SAMPLED_PREPONED\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_disable_aborts_pending_attempts() {
    sim_cli::run_case(
        "concurrent_assertions",
        "disable_async",
        "DISABLE_PASS\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_preserve_overlapping_attempt_order() {
    sim_cli::run_case(
        "concurrent_assertions",
        "overlap_order",
        "OVERLAP_PASS\nOVERLAP_PASS\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_drop_pending_attempts_at_end_of_simulation() {
    sim_cli::run_case("concurrent_assertions", "end_pending", "", "", &[]);
}

#[test]
fn concurrent_assertions_account_for_vacuous_successes() {
    // The completed pass-action process is reclaimed before `$finish`, leaving
    // the clock and initial processes registered.
    sim_cli::run_case(
        "concurrent_assertions",
        "vacuity",
        "VACUOUS_PASS\n",
        "INFO: vacuity.sv:15:12: [SIM-001] (tb @ 2 ns) $finish called\nINFO: [SIM-008] simulation statistics: processes=2\nINFO: [SIM-008] assertion vacuous=1\n",
        &[],
    );
}

/// Run `action_retention` for `cycles` posedges on every value backend and
/// return the `$finish(2)` process statistic per backend/optimizer label.
fn action_retention_processes(cycles: u64) -> std::collections::BTreeMap<String, u64> {
    let define = format!("CYCLES={cycles}");
    // Hand-derived: the sampled count at posedge k is k-1, so every attempt
    // passes (three vacuously) and `$rose(count[0])` matches at even k.
    let stdout = format!("passes={cycles} fails=0 covers={}\n", cycles / 2);
    let finish = format!(
        "INFO: action_retention.sv:31:9: [SIM-001] (tb @ {}) $finish called\n",
        crate::sim_harness::sim_time(2000 * cycles, 1000)
    );
    let tail = format!(
        "INFO: [SIM-008] assertion counts: assert_failed=0 assume_failed=0 cover={}\nINFO: [SIM-008] assertion vacuous=3\n",
        cycles / 2
    );
    let counts = std::cell::RefCell::new(std::collections::BTreeMap::new());
    sim_cli::run_case_checked_matrix(
        "concurrent_assertions",
        "action_retention",
        &["--define", &define],
        &|label, output| {
            let stderr = crate::sim_harness::strip_lint_reports(&output.stderr);
            assert!(output.status.success(), "{label}: {stderr}");
            assert_eq!(String::from_utf8_lossy(&output.stdout), stdout, "{label}");
            let rest = stderr
                .strip_prefix(finish.as_str())
                .and_then(|rest| {
                    rest.strip_prefix("INFO: [SIM-008] simulation statistics: processes=")
                })
                .unwrap_or_else(|| panic!("{label}: unexpected stderr {stderr:?}"));
            let (count, rest) = rest.split_once('\n').expect("statistics line");
            assert_eq!(rest, tail, "{label}");
            counts
                .borrow_mut()
                .insert(label.to_owned(), count.parse().expect("process count"));
        },
    );
    counts.into_inner()
}

#[test]
fn concurrent_assertions_release_completed_actions_and_history() {
    // 4x the cycles runs 4x the action processes; reclaimed processes leave
    // the registry exactly as large, and only the three static processes live.
    let short = action_retention_processes(50);
    let long = action_retention_processes(200);
    assert!(!short.is_empty());
    assert_eq!(short, long);
    assert!(short.values().all(|count| *count <= 3), "{short:?}");
}

#[test]
fn concurrent_assertions_lower_consecutive_repetition() {
    sim_cli::run_case(
        "concurrent_assertions",
        "unsupported_repetition",
        "REPETITION_PASS\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_lower_sequence_concatenation() {
    // At the second edge the first attempt matches, and the new attempt
    // succeeds vacuously because `first` is false. Both run the pass action.
    sim_cli::run_case(
        "concurrent_assertions",
        "sequence_concat",
        "CONCAT_PASS\nCONCAT_PASS\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_keep_unbounded_repetition_active() {
    sim_cli::run_case(
        "concurrent_assertions",
        "sequence_unbounded",
        "UNBOUNDED_PASS\nUNBOUNDED_PASS\nUNBOUNDED_PASS\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_preserve_sequence_combinator_endpoints() {
    sim_cli::run_case(
        "concurrent_assertions",
        "sequence_combinators",
        "OR_PASS\nAND_PASS\nINTERSECT_PASS\nTHROUGHOUT_PASS\nWITHIN_PASS\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_keep_first_match_following_endpoint() {
    // One nonvacuous completion and false antecedents at the second and
    // third edges each execute the assertion's pass action.
    sim_cli::run_case(
        "concurrent_assertions",
        "sequence_first_match",
        "FIRST_MATCH_PASS\nFIRST_MATCH_PASS\nFIRST_MATCH_PASS\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_allow_nonconsecutive_repetition_gaps() {
    sim_cli::run_case(
        "concurrent_assertions",
        "sequence_nonconsecutive",
        "NONCONSECUTIVE_PASS\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_preserve_zero_and_ranged_delays() {
    // The first edge matches `zero`. The second matches the pending ranged
    // attempt and starts one vacuous success for each assertion.
    sim_cli::run_case(
        "concurrent_assertions",
        "sequence_ranges",
        "ZERO_PASS\nZERO_PASS\nRANGED_PASS\nZERO_PASS\nRANGED_PASS\nRANGED_PASS\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_expand_named_sequence_and_property_instances() {
    sim_cli::run_case(
        "concurrent_assertions",
        "property_instances",
        "PROPERTY_INSTANCE_PASS\nDEFAULT_ARGUMENT_PASS\nDISABLE_ARGUMENT_PASS\nPROPERTY_NOT_PASS\nPROPERTY_AND_PASS\nNAMED_COMPOSITION_PASS\nNAMED_OR_PASS\nNAMED_NOT_PASS\nPROPERTY_IFF_PASS\nPROPERTY_IMPLIES_PASS\nSEQUENCE_INSTANCE_PASS\nSEQUENCE_NAMED_ARGS_PASS\nPROPERTY_INSTANCE_PASS\nDEFAULT_ARGUMENT_PASS\nDISABLE_ARGUMENT_PASS\nPROPERTY_NOT_PASS\nPROPERTY_AND_PASS\nNAMED_COMPOSITION_PASS\nNAMED_OR_PASS\nNAMED_NOT_PASS\nPROPERTY_IFF_PASS\nPROPERTY_IMPLIES_PASS\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_isolate_local_match_item_state() {
    sim_cli::run_case(
        "concurrent_assertions",
        "h24_local_match",
        "H24_CALL_PASS\nH24_LOCAL_PASS\nH24_LOCAL_PASS\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_keep_branch_local_match_state_isolated() {
    sim_cli::run_case(
        "concurrent_assertions",
        "h24_branch_locals",
        "H24_BRANCH_PASS\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_block_expect_until_its_endpoint() {
    sim_cli::run_case("concurrent_assertions", "expect", "EXPECT_PASS\n", "", &[]);
}

#[test]
fn concurrent_assertions_expect_runs_one_attempt_from_an_expect_only_block() {
    sim_cli::run_case(
        "concurrent_assertions",
        "expect_single_attempt",
        "PREDICATE_FAIL 2\nSEQUENCE_FAIL 3\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_gate_their_clock_by_iff() {
    sim_cli::run_case(
        "concurrent_assertions",
        "clock_iff",
        "LATE 20000\nEXPLICIT 30000\nLATE 30000\nSAMPLED 30000\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_gate_nested_iff_clocks() {
    sim_cli::run_case(
        "concurrent_assertions",
        "nested_clock_iff",
        "PASS 20\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_expose_sequence_matched_endpoint() {
    sim_cli::run_case(
        "concurrent_assertions",
        "sequence_matched",
        "MATCHED_PASS\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_control_named_instances_and_kill_attempts() {
    sim_cli::run_case(
        "concurrent_assertions",
        "assertion_control",
        "ON_PASS\nOFF_REENABLED\nON_PASS\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_control_hierarchy_selectors() {
    sim_cli::run_case(
        "concurrent_assertions",
        "assertion_control_hierarchy",
        "HIERARCHY_PASS\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_capture_local_formal_defaults() {
    sim_cli::run_case(
        "concurrent_assertions",
        "h24_formal_default",
        "H24_DEFAULT_PASS\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_run_recursive_named_properties() {
    sim_cli::run_case(
        "concurrent_assertions",
        "recursive_instance",
        "FAIL\nFAIL\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_nullify_juxtaposed_call_site_clocks() {
    sim_cli::run_case(
        "concurrent_assertions",
        "juxtaposed_clock_instance",
        "FAIL\nPASS\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_apply_bounded_abort_and_conditional_controls() {
    sim_cli::run_case(
        "concurrent_assertions",
        "h25_controls",
        "H25_CONDITIONAL_PASS\nH25_ABORT_ACCEPT\nH25_ABORT_ACCEPT\nH25_CONDITIONAL_PASS\nH25_ABORT_ACCEPT\nH25_CONDITIONAL_PASS\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_inherit_default_clocking() {
    sim_cli::run_case(
        "concurrent_assertions",
        "h25_default_clock",
        "H25_DEFAULT_CLOCK_PASS\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_advance_legal_multiclock_sequence_boundaries() {
    sim_cli::run_case(
        "concurrent_assertions",
        "h25_multiclock",
        "H25_MULTICLOCK_ZERO_PASS\nH25_MULTICLOCK_PASS\n",
        "",
        &[],
    );
}

/// Every assertion and sampled-value clock ticks on its own clock only. clka ticks 20 times
/// (5..195, tick k samples n == k), clkb 12 times (8..184), never together; `noise` changes
/// every time unit and clocks nothing. `m` matches on n[1:0] == 3 (ticks 3, 7, 11, 15, 19) and
/// each match ends on the next clkb tick; `d` loses the tick at 5 to its disable (rst falls at
/// 12); `r` reads `$past(n)` as the previous tick's sample (initial 0 on tick 0); `s` samples
/// `noise` as 1 on every clkb tick except the first (initial 0).
#[test]
fn concurrent_assertions_tick_only_on_their_own_clocks() {
    sim_cli::run_case(
        "concurrent_assertions",
        "clock_fanout",
        "a 10 10 b 12 0 m 4 15 m2 12 0 d 19 r 19 1 s 11 1\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_visit_only_the_clocks_that_ticked() {
    sim_cli::run_case(
        "concurrent_assertions",
        "clock_marks",
        "fast fails 6 sum 5263\nfast 0 x1\nfast 3 x1\nfast 5 x2\nfast 77 x1\nfast 99 x1\n\
         slow fails 2 sum 3120\nslow 19 x1\nslow 59 x1\nneg 1 any 51\n",
        "INFO: clock_marks.sv:66:5: [SIM-001] (tb @ 58 ns) $finish called\n",
        &[],
    );
}

/// Six ticks (5..55 ns). `bad` fails every tick it is on (off for 35 and 45 ns), `late` only its
/// assert; the X constant fails, the constant with a known 1 bit holds; the disabled attempt of
/// 5 ns reports nothing; the gated clock ticks from 15 ns. The constant asserts and assumes of
/// `good`, which are never evaluated, report nothing either.
#[test]
fn concurrent_assertions_with_constant_properties_keep_their_results() {
    sim_cli::run_case(
        "concurrent_assertions",
        "constant_properties",
        "good 0 0 bad 4 4 late 6 0\npass 6 cover 6 gated 5 x 6 half 0 dis 5\n",
        "INFO: constant_properties.sv:49:9: [SIM-001] (tb @ 62 ns) $finish called\n",
        &[],
    );
}

/// 40 ticks (5..395 ns) of 1,200 generated assertions and four more on one clock. `rst`
/// disables the ticks at 5 and 205 ns and the attempts pending at 201 ns; the kill at 142 ns ends
/// `g[77].a_next`'s attempt of 135 ns, which would fail at 145 ns. Every `a_shown` attempt begun
/// at n[2:0] == 6 fails a tick later.
#[test]
fn concurrent_assertions_reuse_predicate_records_and_attempts() {
    sim_cli::run_case(
        "concurrent_assertions",
        "predicate_records",
        "75 a_shown fails\n155 a_shown fails\n235 a_shown fails\n315 a_shown fails\n\
         395 a_shown fails\nnext 164 now 174 plain 40 seq 0 prop 5\n",
        "INFO: predicate_records.sv:47:9: [SIM-001] (tb @ 400 ns) $finish called\n",
        &[],
    );
}

/// Predicate assertions evaluated per clock edge in line report the
/// reference's failures in declaration order between assertions that call a
/// function, under controls after a tick and between ticks, disable pulses
/// and unknown predicates, with the vacuity count of every other predicate
/// assertion.
#[test]
fn concurrent_assertions_batch_predicates_per_clock_edge() {
    sim_cli::run_case(
        "concurrent_assertions",
        "batched_predicates",
        "15 c_dis\n35 c_off\n35 c_kill\n35 c_pending\n\
         55 c_dis\n75 c_off\n75 c_kill\n75 c_pending\n\
         95 c_dis\n115 c_off\n115 c_kill\n115 c_pending\n\
         135 c_dis\n155 c_off\n155 c_kill\n155 c_pending\n\
         175 c_dis\n195 c_pending\n235 c_off\n235 c_kill\n\
         235 c_pending\n275 c_off\n275 c_pending\n295 c_dis\n\
         315 c_off\n315 c_kill\n315 c_pending\n335 c_dis\n\
         465 o1\n465 o2\n465 o3\n465 o4\n\
         465 o5\nge 19 neg 1 slow 23 arr 0 smp 0 x 76\n",
        "INFO: batched_predicates.sv:101:9: [SIM-001] (tb @ 768 ns) $finish called\n\
         INFO: [SIM-008] simulation statistics: processes=7\n\
         INFO: [SIM-008] assertion counts: assert_failed=152 assume_failed=0 cover=0\n\
         INFO: [SIM-008] assertion vacuous=5537\n",
        &[],
    );
}

/// Predicate assertions whose inputs hold for many ticks report the
/// reference's failures when sampled signals, an NBA register, a wide vector,
/// an indexed cell, `$past` and value change histories, x and z values, a
/// disable condition or a control task change them, with the vacuity count
/// of evaluating every tick, and the same with VPI, where none is batched.
#[test]
fn concurrent_assertions_follow_every_input_of_settled_predicates() {
    let expected = "105 a_vac\n115 a_vac\n125 a_not\n135 a_not\n155 a_past2\n205 a_rose\n\
                    225 a_pastc\n225 a_q\n235 a_pastc\n235 a_fell\n245 a_pastc\n305 a_stable\n\
                    305 a_wide\n315 a_wide\n325 a_stable\n425 a_mem\n435 a_mem\n465 a_mem\n\
                    545 a_dis\n555 a_dis\n605 a_dis\n625 a_ctl\n655 a_ctl\n725 a_x\n\
                    775 a_next\n825 a_gate\n835 a_gate\n845 a_gate\n875 a_clk2\n885 a_clk2\n\
                    895 gen 7\n";
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            "concurrent_assertions",
            "settled_predicates",
            expected,
            "INFO: settled_predicates.sv:113:13: [SIM-001] (tb @ 930 ns) $finish called\n\
             INFO: [SIM-008] simulation statistics: processes=6\n\
             INFO: [SIM-008] assertion counts: assert_failed=31 assume_failed=0 cover=0\n\
             INFO: [SIM-008] assertion vacuous=3172\n",
            &[],
            args,
        );
    }
}

/// History domains whose sample reads only signal and cell images repeat
/// their newest sample while none of those images changes: every `$past`
/// depth, an expression, a wide vector and a part of it, an indexed cell,
/// the value change functions, a gated and a differently clocked `$past`
/// and x and z values print what the reference prints at each tick, also
/// with VPI.
#[test]
fn history_domains_follow_the_images_their_samples_read() {
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            "concurrent_assertions",
            "followed_domains",
            include_str!("fixtures/sim/concurrent_assertions/followed_domains.out"),
            "INFO: followed_domains.sv:60:13: [SIM-001] (tb @ 480 ns) $finish called\n\
             INFO: [SIM-008] simulation statistics: processes=5\n",
            &[],
            args,
        );
    }
}

/// More assertions and sampled signals than one registration table holds:
/// each of 1100 generate blocks reports its own index, from the first table,
/// its end and the second, in each optimizer mode, and with VPI, where no
/// assertion is batched.
#[test]
fn concurrent_assertions_register_from_several_tables() {
    let expected = "15 a 0\n45 c 1\n85 s 2\n105 d 3\n135 d 1023\n165 a 1024\n195 c 1025\n\
                    235 s 1026\n255 d 1099\n345 a 1024\n405 c 1025\n420 done\n";
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            "concurrent_assertions",
            "registration_tables",
            expected,
            "INFO: registration_tables.sv:57:9: [SIM-001] (tb @ 420 ns) $finish called\n",
            &[],
            args,
        );
    }
}

/// The actions of six generate blocks' assertions, which differ only in the
/// block's own values, share one body per action: each pass and fail
/// action, one that waits before it reports, a negated sequence's and a
/// procedural assertion's report their own block, in each optimizer mode
/// and with VPI.
#[test]
fn concurrent_assertion_actions_share_one_body_per_shape() {
    let expected = "15 a 2 K=23 mine=14\n45 a 4 K=43 mine=28\n55 a 4 K=43 mine=28\n55 p 4\n\
                    87 d 3 K=33\n115 q 5 mine=35\n145 a 0 K=3 mine=0\npasses 0 17\n\
                    passes 1 18\npasses 2 17\npasses 3 18\npasses 4 16\npasses 5 18\n";
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            "concurrent_assertions",
            "shared_actions",
            expected,
            "INFO: shared_actions.sv:43:9: [SIM-001] (tb @ 180 ns) $finish called\n",
            &[],
            args,
        );
    }
}

/// Registration rows hold no address (`llg_rt.h`, registration tables): on
/// Linux hosts with binutils, the model of 1100 assertions over sampled
/// values has no load-time relocation in a registration table, and, unless
/// a sanitizer instruments it, few in data no symbol names, where a compiler
/// gathering a table's stored addresses into constants would put one per
/// address.
#[test]
fn registration_tables_need_no_relocation_per_row() {
    let (directory, output) = sim_cli::run_case_keeping_dir(
        "concurrent_assertions",
        "registration_relocations",
        true,
        &[],
        &[],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "120 done\n");
    if !cfg!(target_os = "linux") {
        return;
    }
    let binary = directory.path().join("build/sim/tb/build/bin/sim");
    let listing = |tool: &str, args: &[&str]| {
        let mut command = Command::new(tool);
        command.args(args).arg(&binary);
        let output = sim_harness::run_command(&mut command, Duration::from_secs(120)).ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    };
    let (Some(symbols), Some(relocations)) = (
        listing("nm", &["-S", "--defined-only"]),
        listing("readelf", &["-rW"]),
    ) else {
        eprintln!("SKIP: no nm or readelf");
        return;
    };
    let mut objects = symbols
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let address = u64::from_str_radix(parts.next()?, 16).ok()?;
            let size = u64::from_str_radix(parts.next()?, 16).ok()?;
            let name = parts.nth(1)?;
            Some((address, size.max(1), name))
        })
        .collect::<Vec<_>>();
    objects.sort_unstable();
    let (mut registration, mut unnamed, mut dynamic) = (0, 0, false);
    for line in relocations.lines() {
        if line.starts_with("Relocation section") {
            dynamic = line.contains("'.rela.dyn'");
            continue;
        }
        let offset = line
            .split_whitespace()
            .next()
            .and_then(|offset| u64::from_str_radix(offset, 16).ok());
        let Some(offset) = offset.filter(|_| dynamic) else {
            continue;
        };
        let at = objects.partition_point(|(address, _, _)| *address <= offset);
        match at
            .checked_sub(1)
            .map(|index| objects[index])
            .filter(|(address, size, _)| offset < address + size)
        {
            Some((_, _, name)) if name.starts_with("llg_reg_") => registration += 1,
            Some(_) => {}
            None => unnamed += 1,
        }
    }
    // Sanitizers add relocated records of their own for each instrumented
    // global or check (a runtime linked shared or static), which are not
    // model data: there only the registration tables count.
    let instrumented = ["__asan_", "__ubsan_", "__tsan_", "__msan_"]
        .iter()
        .any(|prefix| symbols.contains(prefix) || relocations.contains(prefix));
    let counted = registration + if instrumented { 0 } else { unnamed };
    // A pointer per row would put at least one relocation per assertion
    // there.
    assert!(
        counted < 128,
        "{registration} relocations in registration tables, {unnamed} in unnamed data \
         (instrumented: {instrumented})"
    );
}

/// Control tasks reach assertions inside loop generate instances: the kill ends `g[1].a_gen`'s
/// attempt of 35 ns but not `g[0].a_gen`'s, which fails at 45 ns, and `g[0].a_imm` stays off at
/// 50 ns while `g[1].a_imm` fails.
#[test]
fn concurrent_assertions_controls_name_generate_instances() {
    sim_cli::run_case(
        "concurrent_assertions",
        "generate_selectors",
        "top 0 gen 1 sub 0 imm 1\n",
        "INFO: generate_selectors.sv:30:9: [SIM-001] (tb @ 69 ns) $finish called\n",
        &[],
    );
}

#[test]
fn concurrent_assertions_resolve_abort_control_variants() {
    sim_cli::run_case(
        "concurrent_assertions",
        "h25_abort_variants",
        // Ticks at 2, 5 and 7: the attempt of tick 2 is aborted at tick 5,
        // the attempt that begins on tick 5 sees the abort condition on its
        // own first tick and is aborted there too (16.13.14; SIM-038 decision
        // S38-D9), and the attempt of tick 7 succeeds vacuously.
        "H25_SYNC_ACCEPT\nH25_SYNC_ACCEPT\nH25_SYNC_ACCEPT\n",
        "",
        &[],
    );
}

#[test]
fn concurrent_assertions_execute_reject_control_variants() {
    sim_cli::run_case("concurrent_assertions", "h25_reject_controls", "", "", &[]);
}

#[test]
fn concurrent_assertions_reject_unbounded_cross_clock_delay() {
    sim_cli::reject_case(
        "concurrent_assertions",
        "h25_unsupported_multiclock",
        "multiclocked sequence",
    );
}

#[test]
fn concurrent_assertions_reject_unresolved_control_scopes() {
    sim_cli::reject_case(
        "concurrent_assertions",
        "unsupported_assertion_scope",
        "expected scope or assertion name",
    );
}

#[test]
fn concurrent_assertions_reject_post_2009_control_builtin() {
    sim_cli::reject_case(
        "concurrent_assertions",
        "unsupported_assertion_argument",
        "is not available in IEEE 2009",
    );
}

#[test]
fn concurrent_assertions_reject_unsupported_control_levels() {
    sim_cli::reject_case(
        "concurrent_assertions",
        "unsupported_assertion_level",
        "bounded assertion control supports only level 0",
    );
}

#[test]
fn concurrent_assertions_evaluate_function_calls_in_every_boolean_position() {
    // Expected output: the reference run of the same file (readme.md).
    sim_cli::run_case(
        "concurrent_assertions",
        "function_calls",
        "p_cons: 15 35 55 75\np_ante: 35\np_nest:\np_static:\np_class:\np_const:\n\
         p_seq: 55\np_rep: 55\np_local: 55\np_dis:\nc_dd:\np_past:\nc_cov: 35\n\
         p_sarg: 45\nm_assume:\nexpect: 35\n",
        "INFO: function_calls.sv:111:5: [SIM-001] (tb @ 90 ns) $finish called\n",
        &[],
    );
}

#[test]
fn concurrent_assertion_call_bodies_read_current_values_outside_sampled_functions() {
    // Expected output: the reference run of the same file (readme.md).
    sim_cli::run_case(
        "concurrent_assertions",
        "function_call_bodies",
        "samp:\npast:\nstable:\narr:\nplain: 5 15 25 35 45 55\n",
        "INFO: function_call_bodies.sv:36:5: [SIM-001] (tb @ 60 ns) $finish called\n",
        &[],
    );
}

#[test]
fn concurrent_assertions_evaluate_function_calls_in_global_clocking_future_functions() {
    // The call forms fail exactly where the inline forms do; the reference
    // needs an extra option for these functions, so no reference output.
    sim_cli::run_case(
        "concurrent_assertions",
        "function_call_future",
        "fails call=2 inline=2\n",
        "INFO: function_call_future.sv:14:87: [SIM-001] (tb @ 100 ns) $finish called\n",
        &[],
    );
}

#[test]
fn concurrent_assertions_reject_function_calls_with_side_effects_or_state() {
    const ILLEGAL: &str = "IEEE 1800-2009 16.6: a function in an assertion expression has only \
                           input and const ref formals, is automatic or preserves no state, and \
                           has no side effects";
    for (fixture, at, text) in [
        (
            "function_call_writes",
            "13:40",
            "illegal call of `tb.note` in a concurrent assertion: it writes `tb.seen`, which is \
             not one of its automatic variables",
        ),
        (
            "function_call_display",
            "12:53",
            "illegal call of `tb.shout` in a concurrent assertion: it calls a display or \
             severity task, a side effect",
        ),
        (
            "function_call_static_local",
            "14:40",
            "illegal call of `tb.count` in a concurrent assertion: it writes `tb.count.c`",
        ),
        (
            "function_call_random",
            "12:3",
            "illegal call of `tb.coin` in a concurrent assertion: it calls a system function \
             that consumes random state",
        ),
    ] {
        sim_cli::reject_case_with_id(
            "concurrent_assertions",
            fixture,
            "CODEGEN-002",
            Some(at),
            text,
        );
        sim_cli::reject_case_with_id(
            "concurrent_assertions",
            fixture,
            "CODEGEN-002",
            Some(at),
            ILLEGAL,
        );
    }
}

#[test]
fn concurrent_assertions_reject_function_calls_without_sampled_values_or_with_outputs() {
    sim_cli::reject_case_with_id(
        "concurrent_assertions",
        "function_call_queue_read",
        "CODEGEN-001",
        Some("14:53"),
        "calling `tb.empty_now` in a concurrent assertion is not supported: its body reads a \
         queue, dynamic array or associative array",
    );
    sim_cli::reject_case(
        "concurrent_assertions",
        "function_call_output",
        "function_call_output.sv:13:40 cannot call a function with output, inout, or ref arguments from a concurrent assertion expression",
    );
}
