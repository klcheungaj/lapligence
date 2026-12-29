//! Clock domains (decision T1-D16): the plain clocked processes that arm one
//! event list wait as one process and run back to back in declaration order
//! when it fires. The fixtures and their expected values:
//! `tests/fixtures/sim/domains/readme.md`.
use llg::core::compile::{compile_checked, CompileOpts};
use llg::core::db::Db;
use llg::sim::{
    codegen::{generate_from_db_with_codegen_options, CodegenOptions},
    opt::OptConfig,
};

use crate::sim_cli;

const SUITE: &str = "domains";

/// The model of `stem`; with `vpi` it keeps the VPI catalog, as `--vpi`
/// does.
fn render(stem: &str, options: &OptConfig, vpi: bool) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sim/domains")
        .join(format!("{stem}.sv"));
    let compiled = compile_checked(&CompileOpts {
        files: vec![path.to_string_lossy().into_owned()],
        top: Some("tb".to_owned()),
        ..Default::default()
    })
    .expect("domain fixture compiles");
    let db = Db::from_slang(&compiled.snapshot).expect("owned domain database");
    generate_from_db_with_codegen_options(
        &db,
        &CodegenOptions {
            optimization: *options,
            vpi,
            ..CodegenOptions::default()
        },
    )
    .expect("domain emit")
    .model_c
}

/// How many event controls of the model join a clock domain: one per member,
/// since each member's body is its own here (no module of these fixtures has
/// the four instances that would share one body) and holds one event
/// control, and no other body calls a join.
fn member_arms(source: &str) -> usize {
    source.matches("llg_domain_join_").count()
}

/// How many processes of `stem` are members, the same in both optimizer
/// modes; a model with the VPI catalog has none. Each member ends its turn
/// once, suspending at its event control without arming it again, and no
/// other body suspends that way.
fn members(stem: &str) -> usize {
    let counts = [OptConfig::default(), OptConfig::none()].map(|options| {
        let source = render(stem, &options, false);
        assert_eq!(
            source.matches("LLG_CO_SUSPEND_AT(").count(),
            member_arms(&source),
            "{stem}: one turn end per member"
        );
        member_arms(&source)
    });
    assert_eq!(counts[0], counts[1], "{stem}: both optimizer modes");
    assert_eq!(
        member_arms(&render(stem, &OptConfig::default(), true)),
        0,
        "{stem}: no members with the VPI catalog"
    );
    counts[0]
}

#[test]
fn processes_on_both_edges_run_in_declaration_order_across_instances() {
    sim_cli::run_case(
        SUITE,
        "edges",
        include_str!("fixtures/sim/domains/edges.out"),
        "INFO: edges.sv:37:5: [SIM-001] (tb @ 41 ns) $finish called\n",
        &[],
    );
    // Three in the testbench and three in each stage.
    assert_eq!(members("edges"), 12);
}

#[test]
fn edge_lists_form_one_domain_per_list() {
    sim_cli::run_case(
        SUITE,
        "lists",
        include_str!("fixtures/sim/domains/lists.out"),
        "INFO: lists.sv:37:5: [SIM-001] (tb @ 45 ns) $finish called\n",
        &[],
    );
    assert_eq!(members("lists"), 7);
}

#[test]
fn the_last_declared_writer_of_a_target_updates_it_last() {
    sim_cli::run_case(
        SUITE,
        "updates",
        include_str!("fixtures/sim/domains/updates.out"),
        "INFO: updates.sv:44:5: [SIM-001] (tb @ 30 ns) $finish called\n",
        &[],
    );
    // All but the $strobe procedure and the initial procedures.
    assert_eq!(members("updates"), 6);
}

#[test]
fn processes_another_process_could_observe_stay_out() {
    sim_cli::run_case(
        SUITE,
        "excluded",
        include_str!("fixtures/sim/domains/excluded.out"),
        "INFO: excluded.sv:50:5: [SIM-001] (tb @ 55 ns) $finish called\n",
        &[],
    );
    // member1, member2, the store of q, the two processes on the divided
    // clock and the reader on the other edge.
    assert_eq!(members("excluded"), 6);
}

/// The event lists the members of a model join, one per domain: each join
/// names its list after the call.
fn domain_lists(source: &str) -> std::collections::BTreeSet<&str> {
    source
        .lines()
        .filter_map(|line| line.find("llg_domain_join_").map(|at| &line[at..]))
        .collect()
}

#[test]
fn members_on_port_copies_of_one_source_form_one_domain() {
    sim_cli::run_case(
        SUITE,
        "port_copies",
        include_str!("fixtures/sim/domains/port_copies.out"),
        "INFO: port_copies.sv:81:5: [SIM-001] (tb @ 15 ns) $finish called\n",
        &[],
    );
    for options in [OptConfig::default(), OptConfig::none()] {
        let source = render("port_copies", &options, false);
        // The registers of the generate loop on the clock and the reset that
        // starts at 0, the two on the clock and the reset that starts at x,
        // the register on the inverted clock and the two leaves: their lists
        // name the first copy of each source.
        let lists = domain_lists(&source);
        assert_eq!(lists.len(), 4, "{lists:#?}");
    }
}

#[test]
fn four_state_and_vector_clocks_wake_their_domains_on_their_edges() {
    sim_cli::run_case(
        SUITE,
        "xz_clock",
        include_str!("fixtures/sim/domains/xz_clock.out"),
        "INFO: xz_clock.sv:47:8: [SIM-001] (tb @ 23 ns) $finish called\n",
        &[],
    );
    assert_eq!(members("xz_clock"), 8);
}

#[test]
fn member_turns_keep_disables_unchanged_updates_and_random_streams() {
    sim_cli::run_case(
        SUITE,
        "turns",
        include_str!("fixtures/sim/domains/turns.out"),
        "INFO: turns.sv:60:8: [SIM-001] (tb @ 85 ns) $finish called\n",
        &[],
    );
    // The registers' process, the observers of `h` and `w` and the printer of
    // the testbench and both processes of each stage; the loop whose control
    // is inside a named block and the random draws stay out.
    assert_eq!(members("turns"), 8);
    // With statement counters in front of each member's event control, which
    // the end of a turn repeats.
    sim_cli::run_case_with_args(
        SUITE,
        "turns",
        include_str!("fixtures/sim/domains/turns.out"),
        "INFO: turns.sv:60:8: [SIM-001] (tb @ 85 ns) $finish called
",
        &[],
        &["--code-coverage=statement"],
    );
}

#[test]
fn a_member_turn_charges_one_step_of_its_budget() {
    sim_cli::run_case(
        SUITE,
        "step_limit",
        include_str!("fixtures/sim/domains/step_limit.out"),
        "INFO: step_limit.sv:20:5: [SIM-001] (tb @ 20 ns) $finish called\n",
        &[],
    );
    assert_eq!(members("step_limit"), 1);
    // Four steps of the loop and one for the turn, twice at 15 ns: the ninth
    // is the second turn's last loop step.
    for &optimized in crate::sim_harness::optimizer_modes() {
        let output = sim_cli::invoke_with_env(
            SUITE,
            "step_limit",
            optimized,
            &[],
            &[("LLG_PROCESS_STEP_LIMIT", "8")],
            &["LLG_ZERO_LOOP_LIMIT", "LLG_NONCONVERGENCE_LIMIT"],
        );
        let seen = sim_cli::observed_output(&output);
        assert_eq!(
            output.status.code(),
            Some(1),
            "optimized={optimized}: {seen}"
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "5 turn acc=0\n15 turn acc=1\n",
            "optimized={optimized}: {seen}"
        );
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(
                "nonconvergent zero-time execution in process `tb` at time 15 (process step limit 8)"
            ),
            "optimized={optimized}: {seen}"
        );
    }
}

/// How many joins of the model name a read set, the members whose idle
/// turns may be skipped (`OptConfig::skip_idle`).
fn skip_sites(source: &str) -> usize {
    source.matches("llg_domain_skip_reads(").count()
}

/// The turns skipped and the turns of members that may skip, from the
/// report of a model built with `LLG_DOMAIN_SKIP_REPORT`.
fn skipped_turns(output: &std::process::Output) -> Option<(u64, u64)> {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let line = stderr
        .lines()
        .find_map(|line| line.strip_prefix("clock domain skips: "))?;
    let (skipped, turns) = line.strip_suffix(" turns")?.split_once(" of ")?;
    Some((skipped.parse().ok()?, turns.parse().ok()?))
}

#[test]
fn idle_member_turns_are_skipped_unless_an_input_is_hidden_or_shared() {
    const FINISH: &str = "INFO: skip.sv:144:5: [SIM-001] (tb @ 1 us) $finish called\n";
    let expected = include_str!("fixtures/sim/domains/skip.out");
    sim_cli::run_case(SUITE, "skip", expected, FINISH, &[]);
    sim_cli::run_case_with_args(SUITE, "skip", expected, FINISH, &[], &["--no-skip-idle"]);
    assert_eq!(members("skip"), 26);

    // Read sets only with the option, which `--no-opt` turns off, and none
    // with the VPI catalog.
    assert_eq!(
        skip_sites(&render("skip", &OptConfig::default(), false)),
        16
    );
    let off = OptConfig {
        skip_idle: false,
        ..OptConfig::default()
    };
    assert_eq!(skip_sites(&render("skip", &off, false)), 0);
    assert_eq!(skip_sites(&render("skip", &OptConfig::none(), false)), 0);
    assert_eq!(skip_sites(&render("skip", &OptConfig::default(), true)), 0);

    skips_most_idle_turns("skip", expected);
}

/// Run `stem` with the skip report, and with the oracle of `LLG_CO_DEBUG`
/// and short probes and retries, under which members subscribe, skip and
/// park again and again and every skipped turn runs and must change nothing:
/// each prints `expected` and, optimized, skips most member turns.
fn skips_most_idle_turns(stem: &str, expected: &str) {
    // Keep any sanitizer or debug flags of the surrounding run.
    let flags = |extra: &str| match std::env::var("LLG_CFLAGS") {
        Ok(flags) if !flags.trim().is_empty() => format!("{flags} {extra}"),
        _ => extra.to_owned(),
    };
    for extra in [
        "-DLLG_DOMAIN_SKIP_REPORT",
        "-DLLG_DOMAIN_SKIP_REPORT -DLLG_CO_DEBUG -DLLG_DOMAIN_SKIP_PROBE=4 -DLLG_DOMAIN_SKIP_RETRY=8",
        "-DLLG_DOMAIN_SKIP_REPORT -DLLG_CO_DEBUG -DLLG_DOMAIN_SKIP_PROBE=2 -DLLG_DOMAIN_SKIP_RETRY=1",
    ] {
        let cflags = flags(extra);
        for &optimized in crate::sim_harness::optimizer_modes() {
            let output = sim_cli::invoke_with_env(
                SUITE,
                stem,
                optimized,
                &[],
                &[("LLG_CFLAGS", cflags.as_str())],
                &[],
            );
            let seen = sim_cli::observed_output(&output);
            assert!(output.status.success(), "{extra} optimized={optimized}: {seen}");
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                expected,
                "{extra} optimized={optimized}: {seen}"
            );
            match skipped_turns(&output) {
                // `--no-opt` leaves skipping off.
                None => assert!(!optimized, "{extra}: no skip report: {seen}"),
                Some((skipped, turns)) => {
                    assert!(optimized, "{extra}: skipped with --no-opt: {seen}");
                    assert!(2 * skipped > turns && skipped <= turns, "{extra}: {seen}");
                }
            }
        }
    }
}

/// Members that each update one cell of a shared array at a constant index
/// (a generate loop's stages) and members that read one cell, also of an
/// array with more cells than a member watches one by one, may all skip
/// their idle turns: each read set names one cell or signal.
#[test]
fn members_of_constant_cells_skip_their_idle_turns() {
    const FINISH: &str = "INFO: cells.sv:41:5: [SIM-001] (tb @ 1 us) $finish called\n";
    let expected = include_str!("fixtures/sim/domains/cells.out");
    sim_cli::run_case(SUITE, "cells", expected, FINISH, &[]);
    let on = render("cells", &OptConfig::default(), false);
    assert_eq!(on.matches("llg_domain_skip_reserve(").count(), 1);
    assert!(on.contains("llg_domain_skip_reserve(15u, 15u);"));
    skips_most_idle_turns("cells", expected);
}

/// Members that read net alias views watch the views' visible cells, which
/// every writer of their nets refreshes (a continuous assignment, an output
/// port, gates, two drivers, a net delay, a force and release of the nets or
/// of the view), so they skip their idle turns and wake on each change; the
/// member bound to a net-array element reads a cell no read set names and
/// runs every turn.
#[test]
fn members_reading_net_alias_views_skip_their_idle_turns() {
    const FINISH: &str = "INFO: views.sv:86:11: [SIM-001] (tb @ 1 us) $finish called\n";
    let expected = include_str!("fixtures/sim/domains/views.out");
    sim_cli::run_case(SUITE, "views", expected, FINISH, &[]);
    sim_cli::run_case_with_args(SUITE, "views", expected, FINISH, &[], &["--no-skip-idle"]);
    let on = render("views", &OptConfig::default(), false);
    assert!(on.contains("llg_domain_skip_reserve(8u, 8u);"), "{on}");
    assert!(on.contains(".visible }"), "{on}");
    assert_eq!(skip_sites(&render("views", &OptConfig::default(), true)), 0);
    skips_most_idle_turns("views", expected);
}

/// Members whose turns read no storage name empty read sets, the only read
/// sets of the model, so the build of the domain readers sorts a list without
/// storage. GCC and Clang models trap where a library function that requires
/// a pointer gets a null one (`qsort` with a count of 0 included); MSVC has
/// no such check. The trap flag is the spelling every supported GCC and Clang
/// accepts; GCC before 13 rejects `-fsanitize-trap=<check>`.
#[test]
fn members_that_read_nothing_name_empty_read_sets() {
    const FINISH: &str = "INFO: empty_reads.sv:21:5: [SIM-001] (tb @ 52 ns) $finish called\n";
    let expected = include_str!("fixtures/sim/domains/empty_reads.out");
    sim_cli::run_case(SUITE, "empty_reads", expected, FINISH, &[]);
    assert_eq!(members("empty_reads"), 2);
    assert_eq!(
        render("empty_reads", &OptConfig::default(), false)
            .matches("llg_domain_skip_reads(LLG_CO_OWNER(ch, llg_proc_t), NULL, 0);")
            .count(),
        2
    );

    let compiler = crate::c_compiler::host_c_compiler();
    if crate::c_compiler::is_msvc(&compiler)
        || crate::c_compiler::cmake_compiler_id(&compiler).is_none()
    {
        eprintln!("SKIP: `{compiler}` is neither GCC nor Clang");
        return;
    }
    const NONNULL_TRAP: &str = "-fsanitize=nonnull-attribute -fsanitize-undefined-trap-on-error";
    let cflags = match std::env::var("LLG_CFLAGS") {
        Ok(flags) if !flags.trim().is_empty() => format!("{flags} {NONNULL_TRAP}"),
        _ => NONNULL_TRAP.to_owned(),
    };
    let output = sim_cli::invoke_with_env(
        SUITE,
        "empty_reads",
        true,
        &[],
        &[("LLG_CFLAGS", cflags.as_str())],
        &[],
    );
    let seen = sim_cli::observed_output(&output);
    assert!(output.status.success(), "{seen}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "{seen}");
}

/// The record a shared body reads its instance's operands from, as the
/// model declares it.
fn shared_records(source: &str) -> Vec<&str> {
    source
        .split("typedef struct {")
        .filter_map(|tail| tail.split_once("} llg_body_record_"))
        .map(|(fields, _)| fields)
        .collect()
}

/// The model reserves room for every read set before any member runs
/// (`llg_domain_skip_reserve`), and a member names its read set at the end
/// of its body, where a jump before its join leads and from where it jumps
/// back: the order of a shared body's operands, which follows their first
/// appearance, and so its record stay as with the option off.
#[test]
fn read_sets_are_reserved_and_named_after_the_body() {
    let on = render("skip", &OptConfig::default(), false);
    let off = render(
        "skip",
        &OptConfig {
            skip_idle: false,
            ..OptConfig::default()
        },
        false,
    );
    // 19 members may skip (the readme lists them); their read sets name 30
    // storages in all.
    assert_eq!(on.matches("llg_domain_skip_reserve(19u, 30u);").count(), 1);
    assert!(!off.contains("llg_domain_skip_reserve("));
    let start = on.find("int32_t llg_model_start(").unwrap();
    let reserve = on.find("llg_domain_skip_reserve(").unwrap();
    assert!(start < reserve && !on[start..reserve].contains("llg_spawn"));

    assert_eq!(skip_sites(&on), 16);
    for (at, _) in on.match_indices("llg_domain_skip_reads(") {
        let function = on[..at]
            .rfind("static llg_co_status_t ")
            .expect("a read set call stands in a coroutine body");
        let body = &on[function..at];
        assert!(body.contains("return LLG_CO_DONE;"), "{body}");
        let back = on[at..].lines().nth(1).unwrap_or_default();
        assert!(back.trim_start().starts_with("goto "), "{back}");
    }
    let records = shared_records(&on);
    assert!(!records.is_empty(), "the four `s` instances share one body");
    assert_eq!(records, shared_records(&off));
}
