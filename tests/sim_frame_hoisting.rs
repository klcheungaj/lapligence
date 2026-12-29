use llg::core::compile::{compile_sources_checked, CompileOpts, OwnedSource};
use llg::core::db::Db;
use llg::sim::codegen::{generate_from_db_with_codegen_options, CodegenOptions};
use llg::sim::execution::ExecutionAnalysisOptions;
use llg::sim::opt::OptConfig;

use crate::c_compiler;
use crate::sim_harness;

fn render_source_with_execution_options(
    name: &str,
    source: &str,
    execution: ExecutionAnalysisOptions,
) -> String {
    let compiled = compile_sources_checked(
        &[OwnedSource::compilation_unit(name, source)],
        &CompileOpts {
            top: Some("tb".to_owned()),
            ..Default::default()
        },
    )
    .expect("valid in-memory frame fixture");
    let database = Db::from_slang(&compiled.snapshot).expect("owned database for frame fixture");
    generate_from_db_with_codegen_options(
        &database,
        &CodegenOptions {
            execution,
            ..Default::default()
        },
    )
    .expect("frame fixture emits C")
    .model_c
}

fn render_fixture(relative: &str) -> String {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let path = root.join("tests/fixtures/sim").join(relative);
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    render_source_with_execution_options(relative, &source, ExecutionAnalysisOptions::default())
}

const FRAME_CALL_SOURCE: &str = r#"
module tb;
    task automatic leaf(input integer n);
        #1;
    endtask
    task automatic middle(input integer n);
        leaf(n);
    endtask
    initial middle(1);
endmodule
"#;

#[test]
fn resume_free_process_keeps_cells_in_frame_and_other_c_locals() {
    let c = render_source_with_execution_options(
        "resume_free_frame.sv",
        r#"
module tb;
    initial begin
        automatic integer left = 20;
        automatic integer right = 22;
        $display("%0d", left + right);
    end
endmodule
"#,
        ExecutionAnalysisOptions::default(),
    );

    // Narrow cells own nothing: without a resume point in their block they
    // are pooled C locals (`Frame::plain_frame_cell`), named by their
    // address, without a scope node.
    assert!(c.contains("llg_nv_put(&_llg_pv_0, 20ULL, 32, 1);"), "{c}");
    assert!(c.contains("llg_nv_put(&_llg_pv_1, 22ULL, 32, 1);"), "{c}");
    assert!(!c.contains("F->_llg_cell_"), "{c}");
    assert!(!c.contains("sv4_t* _llg_local_"), "{c}");
    assert!(!c.contains("llg_value_scope_t _llg_cell_scope_"), "{c}");
    assert!(
        c.contains("llg_value_scope_t* _llg_frame_base = llg_value_scope_mark();"),
        "{c}"
    );
}

/// A cell whose block has a resume point is a pooled frame field, one whose
/// block has none a pooled C local.
#[test]
fn nested_scope_cells_are_c_locals_or_frame_fields_by_resume_points() {
    let c = render_source_with_execution_options(
        "narrow_nested_scope.sv",
        r#"
module tb;
    initial begin
        automatic integer across_wait = 1;
        begin
            automatic integer leaf = 2;
            across_wait = leaf;
        end
        #1;
        $display("%0d", across_wait);
    end
endmodule
"#,
        ExecutionAnalysisOptions::default(),
    );

    assert!(c.contains("llg_nv_put(&F->_llg_qv_0, 1ULL, 32, 1);"), "{c}");
    assert!(c.contains("llg_nv_put(&_llg_pv_1, 2ULL, 32, 1);"), "{c}");
    assert!(c.contains("    sv4_t _llg_qv_0;\n"), "{c}");
    assert!(!c.contains("llg_value_scope_register("), "{c}");
}

#[test]
fn coroutine_model_emits_root_arguments_polled_frames_and_descriptors() {
    let c = render_source_with_execution_options(
        "frame_calls.sv",
        FRAME_CALL_SOURCE,
        ExecutionAnalysisOptions::default(),
    );

    assert!(c.contains("llg_co_frame_t co;"), "{c}");
    assert!(c.contains("sv4_t a0;\n    int32_t depth;"), "{c}");
    assert!(c.contains("fn_tb_leaf_frame_t c0;"), "{c}");
    assert!(c.contains("LLG_CO_CALL(co, ch,"), "{c}");
    assert!(c.contains("fn_tb_leaf, &F->"), "{c}");
    assert!(
        c.contains("&fn_tb_leaf_desc, offsetof(fn_tb_middle_frame_t, "),
        "{c}"
    );
    assert!(c.contains("LLG_CO_ROOT_FRAME_OK(p_tb_proc_"), "{c}");
    assert!(c.contains("LLG_CO_ANCHORED_OK(fn_tb_leaf_frame_t)"), "{c}");
    assert!(
        c.contains("static const llg_co_desc_t fn_tb_leaf_desc LLG_MAYBE_UNUSED = { fn_tb_leaf"),
        "{c}"
    );
}

#[test]
fn poll_depth_one_emits_an_anchored_stackless_call() {
    let c = render_source_with_execution_options(
        "anchored_frame.sv",
        FRAME_CALL_SOURCE,
        ExecutionAnalysisOptions {
            poll_depth_max: 1,
            ..Default::default()
        },
    );

    assert!(c.contains("LLG_CO_ANCHORED(fn_tb_leaf_frame_t) a0;"), "{c}");
    assert!(c.contains("LLG_CO_CALL_ANCHOR(co, ch,"), "{c}");
    assert!(c.contains("&fn_tb_leaf_desc, &F->"), "{c}");
    assert!(
        !c.contains("&fn_tb_leaf_desc, offsetof(fn_tb_middle_frame_t"),
        "{c}"
    );
}

#[test]
fn recursive_timing_task_uses_the_process_arena() {
    let c = render_source_with_execution_options(
        "recursive_frame.sv",
        r#"
module tb;
    task automatic recurse(input integer n);
        if (n) begin
            #1;
            recurse(n - 1);
        end
    endtask
    initial recurse(2);
endmodule
"#,
        ExecutionAnalysisOptions::default(),
    );

    assert!(c.contains("llg_co_anchor_t* _llg_arena_call_"), "{c}");
    assert!(
        c.contains("LLG_CO_ARENA_ENTER(ch, &fn_tb_recurse_desc"),
        "{c}"
    );
    assert!(c.contains("LLG_CO_ANCHOR_FRAME(F->"), "{c}");
    assert!(c.contains("LLG_CO_CALL_ARENA(co, ch,"), "{c}");
    assert!(!c.contains("F->arena"), "{c}");
    assert!(c.contains("if (F->depth >= 256)"), "{c}");
}

#[test]
fn waited_virtual_interface_ref_task_keeps_its_own_frame() {
    let c = render_source_with_execution_options(
        "vif_ref_event_frame.sv",
        r#"
interface ifc;
    logic [1:0] source;
endinterface
module tb;
    // A virtual-interface `ref` formal read by an event control is a typed
    // parameter: the task keeps its own frame and locals instead of being
    // expanded into its caller (SIM-009).
    ifc port();
    virtual ifc handle;
    task automatic await_edge(ref virtual ifc v);
        integer local_value;
        @(posedge v.source[0]);
        local_value = 1;
    endtask
    initial begin
        handle = port;
        await_edge(handle);
    end
endmodule
"#,
        ExecutionAnalysisOptions::default(),
    );

    assert!(c.contains("fn_tb_await_edge_frame_t;"), "{c}");
    assert!(c.contains("    void ** r0;\n"), "{c}");
}

#[test]
fn ref_formal_event_tasks_are_specialized_per_static_actual() {
    let c = render_source_with_execution_options(
        "ref_event_specialization.sv",
        r#"
module tb;
    logic first, second;
    task automatic await_edge(ref logic source);
        @(posedge source);
    endtask
    task automatic forward(ref logic source);
        await_edge(source);
    endtask
    initial begin
        forward(first);
        forward(first);
        forward(second);
    end
endmodule
"#,
        ExecutionAnalysisOptions::default(),
    );

    // One clone per distinct signal, shared by every call site.
    let definitions = |name: &str| {
        c.lines()
            .filter(|line| line.starts_with(&format!("static llg_co_status_t {name}__spec")))
            .filter(|line| line.ends_with(") {"))
            .count()
    };
    assert_eq!(definitions("fn_tb_await_edge"), 2, "{c}");
    assert_eq!(definitions("fn_tb_forward"), 2, "{c}");
}

#[test]
fn input_event_formal_task_is_a_typed_callee_with_a_by_value_handle() {
    let c = render_source_with_execution_options(
        "event_formal_callee.sv",
        r#"
module tb;
    event wake;
    task automatic await_event(event ev);
        integer local_value;
        @(ev);
        local_value = 1;
    endtask
    initial await_event(wake);
endmodule
"#,
        ExecutionAnalysisOptions::default(),
    );

    assert!(c.contains("fn_tb_await_event_frame_t"), "{c}");
    assert!(c.contains("llg_event_t a0;"), "{c}");
    assert!(c.contains("->object : NULL }"), "{c}");
    assert!(c.contains("LLG_CO_CALL"), "{c}");
}

#[test]
fn final_blocks_keep_c_stack_storage() {
    let c = render_source_with_execution_options(
        "final_stack.sv",
        r#"
module tb;
    final begin
        integer value = 1;
        $display("%0d", value);
    end
endmodule
"#,
        ExecutionAnalysisOptions::default(),
    );

    assert!(!c.contains("p_tb_proc_0_frame_t"), "{c}");
    assert!(c.contains("static void p_tb_proc_0(void)"), "{c}");
    assert!(c.contains("llg_spawn_final(p_tb_proc_0"), "{c}");
}

#[test]
fn concurrent_assertion_actions_register_their_root_descriptors() {
    let c = render_source_with_execution_options(
        "assertion_action_frame.sv",
        r#"
module tb;
    logic clk;
    always #1 clk = ~clk;
    initial begin
        clk = 1'b0;
        #2 $finish;
    end
    check: assert property (@(posedge clk) 1'b1)
        $display("PASS");
endmodule
"#,
        ExecutionAnalysisOptions::default(),
    );

    let registration = c
        .lines()
        .find(|line| line.contains(".form = LLG_ASSERTION_FORM_PREDICATE"))
        .expect("concurrent assertion registration");
    assert!(registration.contains(".pass_desc = "), "{registration}");
    // The descriptor is a reference its table stores.
    let opening = "llg_reg_assertion_refs_0(volatile llg_reg_ref_t* refs) {";
    let refs = &c[c.find(opening).expect("assertion references")..];
    let refs = &refs[..refs.find("\n}\n").expect("end of the references")];
    assert!(refs.contains("_desc;"), "{refs}");
    assert!(!refs.contains("llg_libaco_desc"), "{refs}");
}

#[test]
fn frames_above_the_embed_limit_are_forced_to_the_arena() {
    let c = render_source_with_execution_options(
        "oversized_frame.sv",
        FRAME_CALL_SOURCE,
        ExecutionAnalysisOptions {
            embed_limit: 1,
            ..Default::default()
        },
    );

    assert!(c.contains("LLG_CO_ARENA_ENTER(ch, &fn_tb_leaf_desc"), "{c}");
    assert!(!c.contains("fn_tb_leaf_frame_t c0;"), "{c}");
    assert!(
        !c.contains("LLG_CO_ANCHORED(fn_tb_leaf_frame_t) a0;"),
        "{c}"
    );
}

#[test]
fn generated_coroutines_pass_gcc_jump_initialization_check() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let Ok(version) = Command::new("gcc").arg("--version").output() else {
        eprintln!("SKIP: gcc not available");
        return;
    };
    if !version.status.success() {
        eprintln!("SKIP: gcc not available");
        return;
    }
    if !c_compiler::is_gnu_gcc("gcc") {
        eprintln!("SKIP: gcc is not GNU GCC; -Wjump-misses-init is GCC-only");
        return;
    }
    let c = render_source_with_execution_options(
        "jump_initialization.sv",
        FRAME_CALL_SOURCE,
        ExecutionAnalysisOptions {
            poll_depth_max: 1,
            ..Default::default()
        },
    );
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut child = Command::new("gcc")
        .args([
            "-x",
            "c",
            "-std=c11",
            "-O2",
            "-Wall",
            "-Wno-unused-function",
            "-Wno-misleading-indentation",
            "-Werror=jump-misses-init",
            "-fsyntax-only",
            "-",
        ])
        .arg(format!("-I{}", root.join("src/sim/rt").display()))
        // Generated with the default value configuration (compact/GMP).
        .arg(format!(
            "-DLLG_SV4_USE_GMP={}",
            llg::sim::value_backend::ValueConfig::default()
                .backend
                .selector()
        ))
        .arg(format!(
            "-DLLG_SV4_GMP_KERNELS={}",
            llg::sim::value_backend::ValueConfig::default()
                .kernel
                .selector()
        ))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start GCC coroutine-frame check");
    child
        .stdin
        .as_mut()
        .expect("GCC stdin")
        .write_all(c.as_bytes())
        .expect("write generated model to GCC");
    let output = child.wait_with_output().expect("wait for GCC frame check");
    assert!(
        output.status.success(),
        "generated coroutine model failed -Werror=jump-misses-init:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn suspension_sites_emit_the_reviewed_one_shot_arms() {
    let mut emitted = render_source_with_execution_options(
        "basic_arms.sv",
        r#"
module tb;
    logic a, b, c, d;
    event first, second;
    initial begin
        #1;
        @(posedge a);
        @(a);
        @(a or b);
        @(first);
        @(first or second);
        @(a or first);
        wait (a && b);
    end
    always @(a or b) b = a;
    assign c = a & b;
    // A combinational member is a function that arms nothing; a delayed
    // continuous assignment stays a process and arms its dependencies.
    assign #1 d = a | b;
endmodule
"#,
        ExecutionAnalysisOptions::default(),
    );
    for fixture in [
        "coroutine_semantics/event_waits.sv",
        "partial_features/clocking_h14_zero.sv",
        "function/timed_task_fork_joins.sv",
        "process_control/control.sv",
        "semaphore/suspend.sv",
        "mailboxes/blocking.sv",
        "concurrent_assertions/expect.sv",
        "partial_features/stop_resume.sv",
    ] {
        emitted.push_str(&render_fixture(fixture));
    }

    for arm in [
        "llg_arm_time(",
        "llg_arm_any(",
        "llg_arm_any_dependencies(",
        "llg_arm_event_dependencies(",
        "llg_arm_any_events(",
        "llg_arm_edge(",
        "llg_arm_event(",
        "llg_arm_events(",
        "llg_arm_event_triggered(",
        "llg_arm_assertion(",
        "llg_arm_order(",
        "llg_arm_mixed(",
        "llg_arm_clocking_cycle(",
        "llg_arm_join(",
        "llg_arm_wait_fork(",
        "llg_arm_process_suspend(",
        "llg_arm_process_await(",
        "llg_arm_semaphore_get(",
        "llg_arm_mailbox_put_value(",
        "llg_arm_mailbox_get_value(",
        "llg_arm_stop(",
    ] {
        assert!(emitted.contains(arm), "missing generated arm {arm}");
    }
    // An arm that can fail reports on its exit branch (`LLG_CO_AWAIT_OR`).
    assert_eq!(
        emitted.matches("LLG_CO_AWAIT(co, ch,").count()
            + emitted.matches("LLG_CO_AWAIT_OR(co, ch,").count(),
        emitted.matches("llg_arm_").count(),
        "every emitted arm must have exactly one numbered await"
    );
}

#[test]
fn coroutine_and_plain_termination_checks_use_their_abi_forms() {
    let c = render_source_with_execution_options(
        "termination_checks.sv",
        r#"
module tb;
    function automatic integer plain_finish(input integer value);
        if (value) $finish;
        plain_finish = value;
    endfunction
    task automatic timed_finish;
        #1;
        $finish;
    endtask
    initial begin
        integer value = plain_finish(0);
        timed_finish();
    end
endmodule
"#,
        ExecutionAnalysisOptions::default(),
    );

    let plain = &c[c
        .find(
            "static void fn_tb_plain_finish(const sv4_t* a0, int32_t depth, sv4_t* _llg_result) {",
        )
        .unwrap()..];
    let plain = &plain[..plain.find("\n}\n").unwrap()];
    assert!(plain.contains("llg_rt_finish_with_level("), "{plain}");
    assert!(
        plain.contains("llg_rt_exiting())) goto _llg_return;"),
        "{plain}"
    );

    let timed = &c[c
        .find("static llg_co_status_t fn_tb_timed_finish(llg_co_frame_t* co, llg_co_chain_t* ch) {")
        .unwrap()..];
    let timed = &timed[..timed.find("\n}\n").unwrap()];
    assert!(timed.contains("LLG_CO_EXIT_CHECK(ch);"), "{timed}");
    assert!(timed.contains("return LLG_CO_DONE;"), "{timed}");
}

#[test]
fn loop_budget_points_propagate_exit_in_both_function_shapes() {
    let c = render_source_with_execution_options(
        "budget_checks.sv",
        r#"
module tb;
    function automatic integer plain_loop(input integer limit);
        integer i;
        plain_loop = 0;
        for (i = 0; i < limit; i++) plain_loop += i;
    endfunction
    task automatic timed_loop(input integer limit);
        integer i;
        for (i = 0; i < limit; i++) #1;
    endtask
    initial begin
        integer value = plain_loop(2);
        timed_loop(value);
    end
endmodule
"#,
        ExecutionAnalysisOptions::default(),
    );

    let plain = &c[c
        .find("static void fn_tb_plain_loop(const sv4_t* a0, int32_t depth, sv4_t* _llg_result) {")
        .unwrap()..];
    let plain = &plain[..plain.find("\n}\n").unwrap()];
    assert!(
        plain.contains("if (llg_budget_check(\"tb.plain_loop\")) goto _llg_return;"),
        "{plain}"
    );
    assert!(plain.contains("goto _llg_return;"), "{plain}");

    let timed = &c[c
        .find("static llg_co_status_t fn_tb_timed_loop(llg_co_frame_t* co, llg_co_chain_t* ch) {")
        .unwrap()..];
    let timed = &timed[..timed.find("\n}\n").unwrap()];
    assert!(
        timed.contains("if (llg_budget_check(\"tb.timed_loop\")) return LLG_CO_EXIT;"),
        "{timed}"
    );
    assert!(timed.contains("return LLG_CO_EXIT;"), "{timed}");
}

fn deep_overlay_source(depth: usize) -> String {
    let mut source = String::from("module tb;\ninteger total;\ninitial begin\n    total = 0;\n");
    for _ in 0..depth {
        source.push_str("    begin\n");
    }
    source.push_str(
        "    automatic integer deepest = 70;\n    #1;\n    total += deepest;\n    if (1) begin\n        automatic integer left = 3;\n        #1;\n        total += left;\n    end else begin\n        automatic integer unused_left = 30;\n        #1;\n        total += unused_left;\n    end\n    if (0) begin\n        automatic integer unused_right = 40;\n        #1;\n        total += unused_right;\n    end else begin\n        automatic integer right = 4;\n        #1;\n        total += right;\n    end\n",
    );
    for _ in 0..depth {
        source.push_str("    end\n");
    }
    source.push_str("    $display(\"PASS %0d\", total);\nend\nendmodule\n");
    source
}

fn assert_strict_c11(model: &str) {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    // Generate (discarded) assembly rather than stopping at `-fsyntax-only`:
    // GCC diagnoses unused static functions only once it compiles the whole
    // unit, while clang (`gcc` on macOS) reports them while parsing.
    let mut child = Command::new("gcc")
        .args([
            "-x",
            "c",
            "-std=c11",
            "-Wall",
            "-Wextra",
            "-pedantic",
            "-Werror",
            "-S",
            "-o",
            "-",
            "-",
        ])
        .arg(format!("-I{}", root.join("src/sim/rt").display()))
        // Generated with the default value configuration (compact/GMP).
        .arg(format!(
            "-DLLG_SV4_USE_GMP={}",
            llg::sim::value_backend::ValueConfig::default()
                .backend
                .selector()
        ))
        .arg(format!(
            "-DLLG_SV4_GMP_KERNELS={}",
            llg::sim::value_backend::ValueConfig::default()
                .kernel
                .selector()
        ))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start strict C11 frame check");
    // Feed the model from another thread: the compiler may write assembly to
    // the stdout pipe before it has consumed all of its input.
    let mut stdin = child.stdin.take().expect("strict C11 stdin");
    let source = model.to_owned();
    let writer = std::thread::spawn(move || stdin.write_all(source.as_bytes()));
    let output = child.wait_with_output().expect("wait for strict C11 check");
    writer
        .join()
        .expect("strict C11 writer")
        .expect("write strict C11 model");
    assert!(
        output.status.success(),
        "deep overlay model failed strict C11 compilation:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

const REPEATED_INSTANCES_SOURCE: &str = r#"
module tb;
    logic clk = 0;
    logic [3:0] d = 4'b1011;
    logic [3:0] q;
    real r0 = 1.5;
    real r1 = 2.5;
    genvar i;
    for (i = 0; i < 4; i = i + 1) begin : g
        always @(posedge clk) q[i] <= d[i];
    end
    initial begin
        #1 clk = 1;
        #1 $display("q=%b r=%0.1f", q, r0 + r1);
        $finish;
    end
endmodule
"#;

/// Every coroutine's `F` cast names a frame type that has exactly one typedef.
fn assert_frame_casts_resolve(c: &str) {
    for line in c.lines() {
        if let Some((ty, _)) = line.trim().split_once("* F = (") {
            assert_eq!(
                c.matches(&format!("\n}} {ty};\n")).count(),
                1,
                "frame type `{ty}` must be defined exactly once"
            );
        }
    }
}

#[test]
fn repeated_instances_share_frames_and_table_driven_startup_runs() {
    std::thread::Builder::new()
        .name("repeated-instances".to_owned())
        .spawn(run_repeated_instances)
        .expect("spawn repeated-instance test")
        .join()
        .expect("repeated-instance test panicked");
}

fn run_repeated_instances() {
    let compiled = compile_sources_checked(
        &[OwnedSource::compilation_unit(
            "repeated_instances.sv",
            REPEATED_INSTANCES_SOURCE,
        )],
        &CompileOpts {
            top: Some("tb".to_owned()),
            ..Default::default()
        },
    )
    .expect("repeated-instance fixture compiles");
    let database = Db::from_slang(&compiled.snapshot).expect("repeated-instance database");

    sim_harness::with_temp_cwd("repeated-instances", |directory| {
        for (variant, options) in [
            ("default", OptConfig::default()),
            ("no-opt", OptConfig::none()),
        ] {
            let c = llg::sim::codegen::generate_from_db_with_opts(&database, &options)
                .map_err(|error| format!("{variant} codegen: {error}"))?
                .model_c;
            // The four generated `always` instances share one frame typedef:
            // five coroutines (with the initial process) need fewer typedefs.
            let typedefs = c
                .matches("typedef struct {\n    llg_co_frame_t co;")
                .count();
            assert!(
                typedefs < 5,
                "{variant}: {typedefs} typedefs for 5 coroutines\n{c}"
            );
            assert!(c.contains("llg_shared_frame_0_t"), "{variant}:\n{c}");
            assert_frame_casts_resolve(&c);
            // Plain static storage and spawns are table-driven loops (a shared
            // class spawns its members from its row range).
            assert!(
                c.contains("static sv4_t* const llg_storage_"),
                "{variant}:\n{c}"
            );
            assert!(c.contains("sv4_destroy(llg_storage_"), "{variant}:\n{c}");
            assert!(
                c.contains("static double* const llg_storage_"),
                "{variant}:\n{c}"
            );
            assert!(
                c.contains("llg_spawn_in_region(llg_model_startup_")
                    || c.contains("llg_spawn_instance_in_region(llg_model_startup_")
                    || c.contains("llg_model_spawn_class("),
                "{variant}:\n{c}"
            );
            assert_strict_c11(&c);
            let executable = llg::sim::build::build_model_cmake(
                &directory.join(variant),
                &[("model.c", c.as_str())],
            )
            .map_err(|error| format!("{variant} build: {error}"))?;
            let output = sim_harness::run_executable(&executable)?;
            if output != "q=1011 r=4.0\n" {
                return Err(format!("{variant}: unexpected output {output:?}"));
            }
        }
        Ok::<(), String>(())
    })
    .expect("repeated-instance fixture runs");
}

#[test]
fn deep_single_child_blocks_compile_and_run_in_both_modes() {
    std::thread::Builder::new()
        .name("deep-overlay".to_owned())
        .stack_size(32 * 1024 * 1024)
        .spawn(run_deep_single_child_blocks)
        .expect("spawn deep overlay test")
        .join()
        .expect("deep overlay test panicked");
}

fn run_deep_single_child_blocks() {
    const DEPTH: usize = 70;
    let source = deep_overlay_source(DEPTH);
    let compiled = compile_sources_checked(
        &[OwnedSource::compilation_unit("deep_overlay.sv", &source)],
        &CompileOpts {
            top: Some("tb".to_owned()),
            ..Default::default()
        },
    )
    .expect("deep overlay fixture compiles");
    let database = Db::from_slang(&compiled.snapshot).expect("deep overlay database");

    sim_harness::with_temp_cwd("deep-overlay", |directory| {
        for (variant, options) in [
            ("default", OptConfig::default()),
            ("no-opt", OptConfig::none()),
        ] {
            let generated = llg::sim::codegen::generate_from_db_with_opts(&database, &options)
                .map_err(|error| format!("{variant} codegen: {error}"))?;
            assert_strict_c11(&generated.model_c);
            let executable = llg::sim::build::build_model_cmake(
                &directory.join(variant),
                &[("model.c", generated.model_c.as_str())],
            )
            .map_err(|error| format!("{variant} build: {error}"))?;
            let output = sim_harness::run_executable(&executable)?;
            if output != "PASS 77\n" {
                return Err(format!(
                    "{variant}: expected {:?}, got {output:?}",
                    "PASS 77\n"
                ));
            }
        }
        Ok::<(), String>(())
    })
    .expect("deep overlay fixture runs");
}

/// Subroutines no call reaches are `LLG_MAYBE_UNUSED` rather than named in
/// `llg_model_start`: a reference there would export them from a split
/// model's unit and keep an out-of-line copy of each.
#[test]
fn uncalled_subroutines_are_marked_unused_not_referenced() {
    let source = render_source_with_execution_options(
        "uncalled.sv",
        "module tb; integer n = 0; \
         function automatic integer never_called(integer x); return x + n; endfunction \
         task automatic never_waited(); #1 n = n + 1; endtask \
         initial begin #1 $display(\"%0d\", n); $finish; end endmodule",
        ExecutionAnalysisOptions::default(),
    );
    for name in ["fn_tb_never_called", "fn_tb_never_waited"] {
        let prototype = source
            .lines()
            .find(|line| line.contains(&format!(" {name}(")) && line.ends_with(");"))
            .unwrap_or_else(|| panic!("no prototype of {name}:\n{source}"));
        assert!(prototype.contains("LLG_MAYBE_UNUSED"), "{prototype}");
    }
    assert!(
        source.contains("static const llg_co_desc_t fn_tb_never_waited_desc LLG_MAYBE_UNUSED"),
        "{source}"
    );
    let start = &source[source.find("int32_t llg_model_start(").unwrap()..];
    let start = &start[..start.find("\n}\n").unwrap()];
    assert!(!start.contains("fn_tb_never_"), "{start}");
    assert_strict_c11(&source);
}

/// Fixed arrays start in declaration order, in a shared table loop or in their
/// own: the bindings of the cells of an array with a contents marker are
/// runtime allocations whose order lays out the index every write looks up,
/// so a reorder changes simulation speed. The waiter on a run-time index
/// gives each array its marker.
#[test]
fn array_storage_starts_in_declaration_order() {
    let source = render_source_with_execution_options(
        "array_order.sv",
        "module tb; logic [7:0] a [4]; real r [3]; bit [15:0] b [2]; logic [7:0] c [5]; \
         logic signed [8:0] d [2]; int i = 1; int n = 0; \
         always @(a[i] or r[i] or b[i] or c[i] or d[i]) n = n + 1; \
         initial begin a[1] = 8'd3; b[0] = 16'd7; c[2] = a[1]; d[1] = -9'sd2; r[2] = 1.5; \
         #1 $display(\"%0d %0d %0d %0d %0.1f\", a[1], b[0], c[2], d[1], r[2]); $finish; end \
         endmodule",
        ExecutionAnalysisOptions::default(),
    );
    let rows = |table: &str| {
        let header = format!("static const llg_array_storage_t {table}[");
        let start = &source[source.find(&header).unwrap_or_else(|| panic!("{source}"))..];
        start[..start.find("\n};").unwrap()]
            .lines()
            .skip(1)
            .map(|row| {
                row.trim_start_matches("    { ")
                    .split(',')
                    .next()
                    .unwrap()
                    .to_owned()
            })
            .collect::<Vec<_>>()
    };
    let start = &source[source
        .find("static void llg_model_storage_defaults(void) {")
        .unwrap()..];
    let mut order = Vec::new();
    let mut tables = Vec::new();
    for line in start[..start.find("\n}\n").unwrap()].lines() {
        let line = line.trim();
        if let Some(table) = line
            .strip_prefix("const llg_array_storage_t* _llg_a = &")
            .and_then(|rest| rest.strip_suffix("[_llg_n];"))
        {
            tables.push(table.to_owned());
            order.extend(rows(table));
        } else if line.ends_with("_llg_contents_dep);") {
            let name = line.split('&').nth(1).unwrap().split('[').next().unwrap();
            order.push(name.to_owned());
        }
    }
    assert_eq!(
        order,
        ["G_tb_a", "G_tb_r", "G_tb_b", "G_tb_c", "G_tb_d"],
        "{start}"
    );
    assert_eq!(tables.len(), 1, "{start}");
    assert_eq!(rows(&tables[0]), ["G_tb_b", "G_tb_c", "G_tb_d"]);
    assert_strict_c11(&source);
}

#[test]
fn generated_net_contribution_slots_are_instance_record_fields() {
    // A `tri0` net keeps its driver slots (a `wire` with one driver per bit
    // is a plain group without slots, below).
    let source = render_source_with_execution_options("net_slots.sv", "module tb; tri0 [3:0] d; for (genvar i=0; i<4; i++) begin : g assign d[i] = i[0]; end initial #1 $finish; endmodule", ExecutionAnalysisOptions::default());
    assert!(
        source.contains("llg_net_write_selected(&g_net_0, I->"),
        "{source}"
    );
    assert_eq!(source.matches("LLG_CO_DISPATCH_BEGIN").count(), 2);
    assert_strict_c11(&source);
    // The drivers of a plain group share one body too: the record holds
    // each driver's bit, and the store names no slot; each bit lies inside
    // the net, so the store applies no window.
    let source = render_source_with_execution_options("net_slots.sv", "module tb; wire [3:0] d; for (genvar i=0; i<4; i++) begin : g assign d[i] = i[0]; end initial #1 $finish; endmodule", ExecutionAnalysisOptions::default());
    assert!(
        source.contains("llg_net_store_in_v(&g_net_0, (int64_t)I->"),
        "{source}"
    );
    assert!(!source.contains("llg_net_write_selected"), "{source}");
    assert_eq!(source.matches("LLG_CO_DISPATCH_BEGIN").count(), 2);
    assert_strict_c11(&source);
}
