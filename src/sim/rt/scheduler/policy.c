
const char* llg_region_name(llg_region_t region) {
    if (region < 0 || region >= LLG_REGION_COUNT) return "invalid";
    return llg_region_names[region];
}

static int32_t region_valid(llg_region_t region) {
    return region >= 0 && region < LLG_REGION_COUNT;
}

static int32_t region_is_reactive(llg_region_t region) {
    return region >= LLG_REGION_REACTIVE && region <= LLG_REGION_POST_RE_NBA_PLI;
}

static int32_t region_is_design(llg_region_t region) {
    return (region >= LLG_REGION_ACTIVE && region <= LLG_REGION_POST_NBA_PLI) ||
           region_is_reactive(region);
}

static int32_t region_is_read_only_now(llg_region_t region) {
    if (!g.running) return 0;
    return region == LLG_REGION_PREPONED || region == LLG_REGION_PREPONED_PLI ||
           (region >= LLG_REGION_PRE_OBSERVED_PLI &&
            region <= LLG_REGION_POST_OBSERVED_PLI) ||
           region == LLG_REGION_POSTPONED || region == LLG_REGION_POSTPONED_PLI;
}

int32_t llg_region_is_read_only(void) {
    return region_is_read_only_now(g.current_region);
}

llg_region_t llg_current_region(void) { return g.current_region; }

static void region_violation(const char* action, llg_region_t region) {
    llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "illegal %s in read-only or completed %s region", action, llg_region_name(region));
    llg_last_failure = 1;
    g.finish = 1;
}

// A packed or real store in a read-only region: applied silently inside a
// Postponed display evaluator's private evaluation (see `private_evaluation`),
// otherwise reported. Returns whether the caller should store unpublished.
static int32_t region_private_store(const char* action) {
    if (g.private_evaluation && g.current_region == LLG_REGION_POSTPONED) return 1;
    region_violation(action, g.current_region);
    return 0;
}

static LLG_HOT int32_t region_can_mutate(const char* action) {
    if (region_is_read_only_now(g.current_region)) {
        region_violation(action, g.current_region);
        return 0;
    }
    return 1;
}

static int32_t callback_region_allowed(llg_region_t region, uint64_t ticks) {
    if (!region_valid(region)) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "invalid execution region %" PRId32 " for callback", (int32_t)region);
        llg_last_failure = 1;
        g.finish = 1;
        return 0;
    }
    if (!g.running || ticks != 0) return 1;
    if (region_is_read_only_now(g.current_region)) {
        if (g.current_region == LLG_REGION_OBSERVED &&
            region == LLG_REGION_REACTIVE)
            return 1;
        region_violation("callback scheduling", g.current_region);
        return 0;
    }
    if (region >= g.current_region) return 1;
    // A writable iterative region can return work to the design/reactive set;
    // the scheduler will drain that set again before reaching Postponed.
    if (region_is_design(region)) return 1;
    llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "illegal callback scheduling from %s to %s at time %llu", llg_region_name(g.current_region), llg_region_name(region), (unsigned long long)g.now);
    llg_last_failure = 1;
    g.finish = 1;
    return 0;
}

static int32_t parse_positive_u64(const char* text, uint64_t* value) {
    if (!text || text[0] == '\0') return 0;
    uint64_t parsed = 0;
    for (const uint8_t* p = (const uint8_t*)text; *p; ++p) {
        if (*p < '0' || *p > '9') return 0;
        uint64_t digit = (uint64_t)(*p - '0');
        if (parsed > (UINT64_MAX - digit) / 10u) return 0;
        parsed = parsed * 10u + digit;
    }
    if (parsed == 0) return 0;
    *value = parsed;
    return 1;
}

static int32_t load_limit(const char* name, uint64_t fallback, uint64_t* value,
                      int32_t* present) {
    const char* text = getenv(name);
    *present = text != NULL;
    if (!text) {
        if (fallback == 0) {
            llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "invalid %s default (must be a positive decimal uint64)", name);
            return 0;
        }
        *value = fallback;
        return 1;
    }
    if (!parse_positive_u64(text, value)) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "invalid %s (must be a positive decimal uint64)", name);
        return 0;
    }
    return 1;
}

int32_t llg_process_steps_limited;

static int32_t configure_limits(void) {
    llg_process_steps_limited = 0;
    int32_t sequence_present = 0;
    if (!load_limit("LLG_SEQUENCE_THREAD_LIMIT", (uint64_t)LLG_SEQUENCE_THREAD_LIMIT,
                    &g.sequence_thread_limit, &sequence_present)) {
        return 0;
    }
    int32_t zero_present = 0;
    if (!load_limit("LLG_ZERO_LOOP_LIMIT", (uint64_t)LLG_ZERO_LOOP_LIMIT,
                    &g.zero_loop_limit, &zero_present)) {
        return 0;
    }

    const char* process_name = "LLG_PROCESS_STEP_LIMIT";
    const char* process_text = getenv(process_name);
    if (!process_text) {
        process_name = "LLG_NONCONVERGENCE_LIMIT";
        process_text = getenv(process_name);
    }
    if (process_text) {
        if (!parse_positive_u64(process_text, &g.process_step_limit)) {
            llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "invalid %s (must be a positive decimal uint64)", process_name);
            return 0;
        }
    } else if (zero_present) {
        // A single zero-time limit is convenient for callers that only need
        // to tighten the guard; the dedicated process setting still wins.
        g.process_step_limit = g.zero_loop_limit;
    } else {
        int32_t process_present = 0;
        if (!load_limit("LLG_PROCESS_STEP_LIMIT",
                        (uint64_t)LLG_PROCESS_STEP_LIMIT,
                        &g.process_step_limit, &process_present)) {
            return 0;
        }
    }
    // UINT64_MAX is the documented "no limit" (SB-D3): no run reaches that
    // many steps in one time step, so it needs no count.
    llg_process_steps_limited = g.process_step_limit != UINT64_MAX;
    return 1;
}

static int32_t configure_stop_policy(void) {
    if (llg_stop_policy_override) {
        g.stop_policy = llg_configured_stop_policy;
        return 1;
    }
    const char* text = getenv("LLG_STOP_POLICY");
    if (!text || strcmp(text, "resume") == 0) {
        g.stop_policy = LLG_STOP_POLICY_RESUME;
        return 1;
    }
    if (strcmp(text, "exit") == 0) {
        g.stop_policy = LLG_STOP_POLICY_EXIT;
        return 1;
    }
    llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "invalid LLG_STOP_POLICY `%s` (expected resume or exit)", text);
    return 0;
}

static int32_t configure_index_checks(void) {
    const char* text = getenv("LLG_INDEX_CHECKS");
    if (!text || strcmp(text, "on") == 0) {
        g.index_checks = 1;
        return 1;
    }
    if (strcmp(text, "off") == 0) {
        g.index_checks = 0;
        return 1;
    }
    llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "invalid LLG_INDEX_CHECKS `%s` (expected on or off)",
            text);
    return 0;
}

int32_t llg_rt_index_checks(void) { return g.index_checks; }

static void llg_rt_report_summary(void); // simulation_control.c

/* The hint of every index-check stop; the emitter appends the same text
 * (`INDEX_CHECK_HINT` in src/sim/ir/calls.rs) to the stops it generates. */
#define LLG_RT_INDEX_CHECK_HINT                                                    \
    "run with --no-index-checks or set simulator.index_checks = false to apply " \
    "the result IEEE 1800 gives instead"

/* The container code that calls this has no exit check after it, and the
 * process must not run on past the access, so the run ends here with status
 * 1 after the end-of-run summary: buffered output is flushed, but final
 * procedures do not run and open waveform files are not completed. */
void llg_rt_index_stop(const char* operation, const char* detail) {
    const char* process = g.current && g.current->name ? g.current->name : NULL;
    /* An invalid access the design made: the design failure id (SIM-009),
     * as the `$cast` and `ref` index-check stops report. */
    llg_msg_hint(LLG_MSG_RUNTIME_FAILURE, NULL, LLG_RT_INDEX_CHECK_HINT, "%s%s%s%s: %s",
                 operation, process ? " in process '" : "", process ? process : "",
                 process ? "'" : "", detail);
    llg_rt_report_summary();
    fflush(NULL);
    exit(1);
}

static int32_t consume_limit(uint64_t* counter, uint64_t limit) {
    if (*counter >= limit) return 0;
    *counter += 1;
    return 1;
}
