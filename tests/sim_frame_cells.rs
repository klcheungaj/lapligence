use llg::core::compile::{compile_checked, CompileOpts};
use llg::core::db::Db;
use llg::sim::codegen::{
    generate_from_db_with_codegen_options, generate_from_db_with_opts, CodegenOptions,
};
use llg::sim::opt::OptConfig;

use crate::sim_cli;

fn database(stem: &str) -> Db {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sim/frame_cells")
        .join(format!("{stem}.sv"));
    let compiled = compile_checked(&CompileOpts {
        files: vec![path.to_string_lossy().into_owned()],
        top: Some("tb".to_owned()),
        ..Default::default()
    })
    .expect("frame cells fixture compiles");
    Db::from_slang(&compiled.snapshot).expect("owned frame cells database")
}

fn render(stem: &str, options: &OptConfig) -> String {
    generate_from_db_with_opts(&database(stem), options)
        .expect("frame cells emit")
        .model_c
}

/// The model C of fixture `stem` with the VPI catalog.
fn render_with_catalog(stem: &str) -> String {
    generate_from_db_with_codegen_options(
        &database(stem),
        &CodegenOptions {
            vpi: true,
            ..Default::default()
        },
    )
    .expect("frame cells emit with the VPI catalog")
    .model_c
}

#[test]
fn nonescaping_cells_survive_resumes_returns_disable_and_frame_reuse() {
    sim_cli::run_case(
        "frame_cells",
        "reuse",
        "cell 3 0.5\ncell 4 0.5\nkept 3\ncell 3 0.5\n",
        "",
        &[],
    );
    for options in [OptConfig::default(), OptConfig::none()] {
        let source = render("reuse", &options);
        // Packed and real cells of at most 64 bits own nothing and register
        // no node (`Frame::cell_owns_nothing`); the string cell keeps its node.
        assert!(!source.contains("llg_value_scope_register("));
        assert!(source.contains("F->_llg_cell_"));
        assert!(source.contains("llg_value_scope_register_object("));
        assert!(source.contains("llg_value_scope_t _llg_cell_scope_"));
    }
}

#[test]
fn zero_resume_cells_survive_finish_until_runtime_unwind() {
    sim_cli::run_case("frame_cells", "finish", "finish 7 0.5\n", "", &[]);
    for options in [OptConfig::default(), OptConfig::none()] {
        let source = render("finish", &options);
        // Owning nothing, the cells register no node the runtime would have
        // to unwind, and in a block without a resume point they are pooled C
        // locals of the process (`Frame::plain_frame_cell`).
        assert!(source.contains("    sv4_t _llg_pv_0 = {0};"));
        assert!(source.contains("    double _llg_pd_0 = 0.0;"));
        assert!(!source.contains("F->_llg_cell_"));
        assert!(!source.contains("llg_value_scope_t _llg_cell_scope_"));
    }
}

#[test]
fn ref_timing_task_local_event_and_detached_capture_keep_heap_cells() {
    sim_cli::run_case(
        "frame_cells",
        "ref_wait_fork",
        "capture 11\njoined 11\ndetached 11\ncapture 12\njoined 12\ndetached 12\n",
        "",
        &[],
    );
    for options in [OptConfig::default(), OptConfig::none()] {
        let source = render("ref_wait_fork", &options);
        assert!(source.contains("llg_value_scope_values(llg_value_scope_begin(1))"));
        assert!(source.contains("llg_fork_with_frame("));
    }
}

/// Blocking stores to locals in proven frame cells publish nothing
/// (`llg_ba_local`); a local a fork branch waits on keeps the publishing
/// write and wakes its waiter. lzc8: the highest set bit i gives 7 - i, no
/// set bit (or only an X bit, which is not true) gives 8. mix(8'hA7, -6):
/// bits 7:0 = A7, 11:8 = 7, 15:12 = 7 ^ 4'hF = 8; mix(8'h3C, 5): 3C, C,
/// C ^ 0 = C. count_up(4) adds 1..4 over four time units; the watched local
/// changes three time units later.
#[test]
fn blocking_stores_to_frame_cells_keep_values_and_observed_locals_wake() {
    sim_cli::run_case(
        "frame_cells",
        "local_stores",
        "lzc 8 7 0 3 8\nmix 87a7 cc3c\nsum 10 at 4\nwoke 9 at 7\n",
        "",
        &[],
    );
    for options in [OptConfig::default(), OptConfig::none()] {
        let source = render("local_stores", &options);
        assert!(source.contains("llg_ba_local(") || source.contains("llg_ba_local_v("));
        // The observed local is no frame cell: its write still publishes.
        assert!(source.contains("llg_ba_from("));
    }
}

#[test]
fn locals_of_bodies_that_read_array_elements_get_frame_cells() {
    sim_cli::run_case(
        "frame_cells",
        "array_reads",
        "sum 176 bits 0110\nsum 380 bits 0110\nfetch 44 xx ff\ncolumn 0101 xxxx\n",
        "",
        &[],
    );
    for options in [OptConfig::default(), OptConfig::none()] {
        let source = render("array_reads", &options);
        // An element read takes no local's address: every local is a cell,
        // none a heap value scope.
        assert!(source.contains("llg_ba_local(") || source.contains("llg_ba_local_v("));
        assert!(!source.contains("llg_value_scope_begin(1)"));
    }
}

#[test]
fn automatic_nba_followed_by_return_preserves_frontend_rejection() {
    sim_cli::reject_case_with_args(
        "frame_cells",
        "nba_return_rejected",
        "nonblocking assignment to automatic variable",
        &[],
    );
}

#[test]
fn local_event_subscription_keeps_heap_identity_until_cancel() {
    sim_cli::run_case(
        "frame_cells",
        "local_event",
        "waiting 7\nfinished\n",
        "",
        &[],
    );
    for options in [OptConfig::default(), OptConfig::none()] {
        let source = render("local_event", &options);
        assert!(source.contains("llg_value_scope_values(llg_value_scope_begin(1))"));
    }
}

#[test]
fn automatic_deferred_readers_preserve_frontend_rejection() {
    sim_cli::reject_case_with_args(
        "frame_cells",
        "deferred_rejected",
        "automatic variable",
        &[],
    );
}

#[test]
fn static_effect_site_keeps_stack_cells() {
    sim_cli::run_case("frame_cells", "static_effect_site", "0 6\n", "", &[]);
    for options in [OptConfig::default(), OptConfig::none()] {
        let source = render("static_effect_site", &options);
        assert!(source.contains("if (llg_static_init_variable) llg_rt_static_effect("));
        // Its locals are the function's pooled C-stack cells.
        let mark = definition(&source, "fn_tb_mark");
        assert!(mark.contains("    sv4_t _llg_pv_"), "{mark}");
        assert!(!mark.contains("llg_value_scope_begin("), "{mark}");
    }
}

/// The C text of the definition of `function` in `source`.
fn definition<'a>(source: &'a str, function: &str) -> &'a str {
    let head = format!(" {function}(");
    let start = source
        .lines()
        .scan(0, |offset, line| {
            let at = *offset;
            *offset += line.len() + 1;
            Some((at, line))
        })
        .find(|(_, line)| line.contains(&head) && line.ends_with('{'))
        .map(|(at, _)| at)
        .unwrap_or_else(|| panic!("no definition of {function}"));
    let end = source[start..]
        .find("\n}\n")
        .map_or(source.len(), |end| start + end);
    &source[start..end]
}

/// Bodies that run only in the Active region store their unobserved locals in
/// line (`Frame::active_locals`): a clock domain member (process 1), a
/// combinational member (process 4), a function only a member calls and a
/// function nothing calls. A function that the initial process, a `$strobe`
/// argument or a task also calls keeps the runtime's store, whose region rules
/// hold in any region. Expected output: a trusted commercial simulator's.
#[test]
fn active_region_bodies_store_unobserved_locals_in_line() {
    sim_cli::run_case(
        "frame_cells",
        "active_locals",
        "rev 80 23\nshow 42\n\
         c0 sr7=00 sum=0080 lead=8 bump=02 twice=00\n\
         c1 sr7=00 sum=00e4 lead=8 bump=27 twice=00\n\
         c2 sr7=00 sum=01b6 lead=8 bump=4c twice=c8\n\
         c3 sr7=00 sum=01c4 lead=8 bump=71 twice=a4\n\
         c4 sr7=00 sum=026d lead=8 bump=96 twice=1c\n\
         c5 sr7=00 sum=02ca lead=8 bump=bb twice=52\n\
         c6 sr7=00 sum=03c5 lead=8 bump=e0 twice=ba\n\
         c7 sr7=80 sum=03e5 lead=0 bump=05 twice=f6\n\
         c8 sr7=64 sum=03f9 lead=1 bump=2a twice=40\n\
         c9 sr7=d2 sum=0407 lead=0 bump=4f twice=28\n\
         strobe 50\n",
        "",
        &[],
    );
    for options in [OptConfig::default(), OptConfig::none()] {
        let source = render("active_locals", &options);
        for function in [
            "fn_tb_lzc8",
            "fn_tb_unused_sum",
            "p_tb_proc_1",
            "p_tb_proc_4",
        ] {
            let body = definition(&source, function);
            assert!(body.contains("llg_nv_store_words("), "{function}:\n{body}");
            assert!(!body.contains("llg_ba_local"), "{function}:\n{body}");
        }
        for function in ["fn_tb_rev8", "fn_tb_inc8", "fn_tb_dbl8"] {
            let body = definition(&source, function);
            assert!(body.contains("llg_ba_local_v("), "{function}:\n{body}");
        }
    }
}

/// With an asynchronous `accept_on` in the model every changing store to a
/// local re-evaluates its condition, so a function only a clock domain member
/// calls keeps the runtime's store. Expected output: a trusted commercial
/// simulator's.
#[test]
fn asynchronous_aborts_keep_the_runtime_store_of_member_locals() {
    sim_cli::run_case(
        "frame_cells",
        "active_locals_abort",
        "c0 q=80\nc1 q=64\nc2 q=d2\nc3 q=0e\nc4 q=a9\nc5 q=5d\nc6 q=fb\nc7 q=20\n\
         c8 q=94\nc9 q=72\nfails 1 kept 0\n",
        "",
        &[],
    );
    for options in [OptConfig::default(), OptConfig::none()] {
        let source = render("active_locals_abort", &options);
        assert!(definition(&source, "fn_tb_rev8").contains("llg_ba_local_v("));
    }
}

/// The variables of a clock domain member's block are static: they keep
/// their values between turns, so they are module storage, not local cells
/// stored in line. Expected output: a trusted commercial simulator's.
#[test]
fn static_block_variables_of_a_member_keep_their_storage() {
    sim_cli::run_case(
        "frame_cells",
        "static_block_vars",
        "c0 q=xx\nc1 q=01\nc2 q=05\nc3 q=0d\nc4 q=09\n",
        "",
        &[],
    );
    for options in [OptConfig::default(), OptConfig::none()] {
        let source = render("static_block_vars", &options);
        // `cnt` and `last` are instance storage (`_ls`), published by `llg_ba_from`.
        assert!(source.matches("llg_ba_from(&_ls").count() >= 2, "{source}");
        assert!(!source.contains("llg_nv_store_words(&_ls"), "{source}");
    }
}

#[test]
fn locals_of_bodies_that_draw_random_values_get_frame_cells() {
    sim_cli::run_case(
        "frame_cells",
        "random_draws",
        "draws 13 40\n",
        "INFO: random_draws.sv:21:5: [SIM-001] (tb @ 0 ps) $finish called\n",
        &[],
    );
    for options in [OptConfig::default(), OptConfig::none()] {
        let source = render("random_draws", &options);
        // `$urandom` and `$urandom_range` take values: the function's locals
        // are cells, written without publication.
        assert!(!source.contains("llg_value_scope_values(llg_value_scope_begin(1))"));
        assert!(!source.contains("llg_ba_from("));
        assert!(source.contains("llg_ba_local"));
    }
}

/// The number of locals in heap value scopes in the C text `body`.
fn heap_locals(body: &str) -> usize {
    body.matches("llg_value_scope_values(llg_value_scope_begin(1))")
        .count()
}

/// A block's automatics take their declared initial value at every entry,
/// also where other statements of their process, task or function (queue
/// methods) are unproven: those exclude only the locals of the scopes that
/// hold them. The loop blocks' narrow locals are pooled cells and their wide
/// ones frame cells outside the address index, in loops with and without
/// delays, in a task two processes run at once and in a recursive function;
/// the formals and top-level locals beside the queue methods keep their heap
/// scopes. Expected output: a trusted commercial simulator's.
#[test]
fn block_automatics_take_their_initial_values_at_every_entry() {
    sim_cli::run_case(
        "frame_cells",
        "block_entry",
        "in  r=0 n=xx w=xxxxxxxxxxxxxxxxxxxxxxxxx c=0 d=4 x=0.0 b=000000000000000000 s=0\n\
         out r=0 n=01 w=0000000000000000000000001 c=5 d=5 x=1.5 b=3fffffffffffffffff s=-1 <5>\n\
         in  r=1 n=xx w=xxxxxxxxxxxxxxxxxxxxxxxxx c=0 d=14 x=0.0 b=000000000000000000 s=-1\n\
         out r=1 n=02 w=1000000000000000000000001 c=5 d=15 x=1.5 b=3fffffffffffffffff s=-2 <5>\n\
         in  r=2 n=xx w=xxxxxxxxxxxxxxxxxxxxxxxxx c=0 d=24 x=0.0 b=000000000000000000 s=-2\n\
         out r=2 n=03 w=2000000000000000000000001 c=5 d=25 x=1.5 b=3fffffffffffffffff s=-3 <5>\n\
         nest 136\n\
         0 worker 1 r=0 in tag=xx acc=1\n\
         1 worker 2 r=0 in tag=xx acc=2\n\
         3 worker 1 r=0 out tag=10 acc=17\n\
         3 worker 1 r=1 in tag=xx acc=1\n\
         5 worker 2 r=0 out tag=20 acc=34\n\
         5 worker 2 r=1 in tag=xx acc=2\n\
         6 worker 1 r=1 out tag=11 acc=18\n\
         9 worker 2 r=1 out tag=21 acc=35\n\
         30 lanes 3 6 9 12 q=3\n\
         49 q=3\n",
        "INFO: block_entry.sv:72:9: [SIM-001] (tb @ 49 ns) $finish called\n",
        &[],
    );
    for options in [OptConfig::default(), OptConfig::none()] {
        let source = render("block_entry", &options);
        assert!(!source.contains("llg_value_scope_register("), "{source}");
        // The first initial process: only its loop's block locals.
        let first = definition(&source, "p_tb_proc_2");
        assert_eq!(heap_locals(first), 0, "{first}");
        assert_eq!(
            first.matches("llg_value_scope_register_cells(").count(),
            3,
            "{first}"
        );
        // The driver: its counter beside the queue method stays in a heap scope.
        let driver = definition(&source, "p_tb_proc_5");
        assert_eq!(heap_locals(driver), 1, "{driver}");
        assert!(
            driver.contains("llg_value_scope_register_cells("),
            "{driver}"
        );
        // The task's formals sit beside its queue method; `tag` and `acc` do not.
        let worker = definition(&source, "fn_tb_worker");
        assert_eq!(heap_locals(worker), 2, "{worker}");
        assert!(
            worker.contains("llg_value_scope_register_cells("),
            "{worker}"
        );
        let nest = definition(&source, "fn_tb_nest_co");
        assert!(nest.contains("llg_value_scope_register_cells("), "{nest}");
    }
    // A catalog model keeps the procedure-wide proof, which the queue method
    // fails, and indexed nodes.
    let catalog = render_with_catalog("block_entry");
    let first = definition(&catalog, "p_tb_proc_2");
    assert!(heap_locals(first) >= 7, "{first}");
    assert!(
        !catalog.contains("llg_value_scope_register_cells("),
        "{catalog}"
    );
}

/// Wide block automatics live when their block is left early: a loop body
/// disabled from inside, a block disabled from another process while its
/// process waits in it, a fork branch killed by `disable fork` and `$finish`
/// inside a block. Their unindexed frame cells end with the block's scopes
/// on each of these paths. Expected output: a trusted commercial simulator's.
#[test]
fn wide_block_automatics_end_on_disable_kill_and_finish() {
    sim_cli::run_case(
        "frame_cells",
        "block_disable",
        "5 step i=0 wide=00.06 narrow=0\n\
         25 step i=2 wide=02.06 narrow=6\n\
         35 step i=3 wide=03.06 narrow=9\n\
         35 waiting held=03\n\
         40 after waiting q=1\n\
         45 branch keep=07 loop=08\n\
         47 killed hits=1\n\
         47 finish last=09\n",
        "INFO: block_disable.sv:51:13: [SIM-001] (tb @ 47 ns) $finish called\n",
        &[],
    );
    for options in [OptConfig::default(), OptConfig::none()] {
        let source = render("block_disable", &options);
        let driver = definition(&source, "p_tb_proc_1");
        assert_eq!(heap_locals(driver), 0, "{driver}");
        assert_eq!(
            driver.matches("llg_value_scope_register_cells(").count(),
            3,
            "{driver}"
        );
        assert!(!source.contains("llg_value_scope_register("), "{source}");
    }
}

/// A `fork ... join_none` branch that reads a block's automatics keeps them
/// in a shared activation frame that outlives the block; the loop variable
/// of the loop holding the fork stays in a heap scope, while a sibling loop's
/// automatics are frame cells. Expected output: a trusted commercial
/// simulator's.
#[test]
fn fork_captured_block_automatics_keep_their_shared_frames() {
    sim_cli::run_case(
        "frame_cells",
        "fork_capture",
        "0 plain=100 wide=x\n\
         0 plain=101 wide=x\n\
         1 branch captured=21 wide=000000002\n\
         2 branch captured=1 wide=000000000\n\
         5 branch captured=11 wide=000000001\n\
         20 done q=1\n",
        "INFO: [SIM-022] simulation ended without $finish (no processes remain) at time 20\n",
        &[],
    );
    for options in [OptConfig::default(), OptConfig::none()] {
        let source = render("fork_capture", &options);
        let process = definition(&source, "p_tb_proc_0");
        assert!(process.contains("llg_frame_new("), "{process}");
        assert_eq!(heap_locals(process), 1, "{process}");
        assert_eq!(
            process.matches("llg_value_scope_register_cells(").count(),
            1,
            "{process}"
        );
    }
}
