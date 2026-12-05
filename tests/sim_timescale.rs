//! End-to-end simulator tests for timescale-aware delays: `#N` delays scale by
//! the calling module's `timescale` unit, `$time`/`$stime` return the current
//! time in the calling module's unit, and `%t` uses the design-wide default
//! `$timeformat` unit.
//!
//! The scheduler runs in design-precision ticks (the finest precision across
//! the design); the codegen scales `#N` up to ticks and `$time` down to the
//! calling module's unit, so observable behavior matches Verilator's
//! per-module timescale practice. Modules without a `timescale` directive
//! default to 1ns/1ps (TIMESCALEMOD behavior). `%t` defaults to the finest
//! design precision, as specified by `$timeformat`.

use crate::sim_harness;
use std::sync::Mutex;

use llg::core::compile;
use llg::sim;

static CWD_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn stime_is_the_32_bit_form_of_time() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let stdout = run_design(
        "stime",
        &[(
            "tb.sv",
            "`timescale 1ns/1ns\n\
             module tb;\n\
                 initial begin\n\
                     #(64'd4294967298);\n\
                     $display(\"time=%0d stime=%0d\", $time, $stime);\n\
                     $finish;\n\
                 end\n\
             endmodule\n",
        )],
    )
    .expect("simulation should run");
    assert_eq!(stdout, "time=4294967298 stime=2\n");
}

/// Compile `sv` in a fresh temp dir, run the simulator, and return its stdout
/// (the hand-simulated trace is documented per test).
fn run_design(name: &str, files: &[(&str, &str)]) -> Result<String, String> {
    sim_harness::with_temp_cwd(name, |dir| {
        let mut paths = Vec::new();
        for (fname, body) in files {
            let p = dir.join(fname);
            std::fs::write(&p, body).expect("write source");
            paths.push(p.to_string_lossy().into_owned());
        }

        // 1. Slang compile + elaborate.
        let out = compile::compile(&compile::CompileOpts {
            files: paths,
            top: Some("tb".to_string()),
            ..Default::default()
        })
        .map_err(|e| format!("compile: {e}"))?;
        if !out.ok() {
            return Err(format!("compile diagnostics: {:?}", out.diagnostics));
        }
        let db =
            llg::core::db::Db::from_slang(&out.snapshot).map_err(|error| format!("db: {error}"))?;

        // 2. Codegen.
        let gen = sim::codegen::generate(&db).map_err(|e| format!("codegen: {e}"))?;

        // 3. Build model + runtime with CMake.
        let exe = sim::build::build_model_cmake(dir, &[("model.c", gen.model_c.as_str())])
            .map_err(|e| format!("cmake: {e}"))?;

        // 4. Run.
        sim_harness::run_executable(&exe)
    })
}

/// (a) Two modules with different timescales: `#5` in a `10ns/1ns` module and `#50` in a
/// `1ns/1ps` module both wake at 50 ns, and each `%t` shows the design-precision value
/// (1 tick = 1 ps, so 50000 ticks).
#[test]
fn timescale_cross_module_units() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let stdout = run_design(
        "cross",
        &[
            (
                "slow.sv",
                "`timescale 10ns/1ns\n\
                 module slow;\n\
                     initial begin\n\
                         #5 $display(\"slow t=%0t\", $time);\n\
                         #5 $display(\"slow t=%0t\", $time);\n\
                     end\n\
                 endmodule\n",
            ),
            (
                "fast.sv",
                "`timescale 1ns/1ps\n\
                 module fast;\n\
                     initial begin\n\
                         #50 $display(\"fast t=%0t\", $time);\n\
                         #50 $display(\"fast t=%0t\", $time);\n\
                     end\n\
                 endmodule\n",
            ),
            (
                "tb.sv",
                "module tb;\n\
                     slow u_slow();\n\
                     fast u_fast();\n\
                     initial begin\n\
                         #95 $display(\"tb t=%0t\", $time);\n\
                         $finish;\n\
                     end\n\
                 endmodule\n",
            ),
        ],
    )
    .expect("simulation should run");
    assert_eq!(stdout, "slow t=50000\nfast t=50000\ntb t=95000\n");
}

/// (b) No timescale → default 1ns/1ps: `#5` gives a local `$time` of 5, and `%t` is in the
/// 1ps design precision, so the displays show 5000 and 15000. `$printtimescale` prints the
/// unit and precision (SV 20.4.1).
#[test]
fn timescale_default_1ns_1ps() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let stdout = run_design(
        "default",
        &[(
            "tb.sv",
            "module tb;\n\
                 reg x;\n\
                 always #5 x = ~x;\n\
                 initial begin\n\
                     $printtimescale;\n\
                     #5 $display(\"t=%0t\", $time);\n\
                     #10 $display(\"t=%0t\", $time);\n\
                     $finish;\n\
                 end\n\
             endmodule\n",
        )],
    )
    .expect("simulation should run");
    assert_eq!(stdout, "Time scale of (tb) is 1ns / 1ps\nt=5000\nt=15000\n");
}

/// (c) Sub-unit delays: `#3` with `timescale 10ns/1ns` is 30 ns, the same as `#30` in a
/// 1ns/1ps module, so both `%t` show 30000 ticks (design precision 1 ps).
#[test]
fn timescale_sub_unit_delay_jumps() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let stdout = run_design(
        "subunit",
        &[
            (
                "big.sv",
                "`timescale 10ns/1ns\n\
                 module big;\n\
                     initial begin\n\
                         #3 $display(\"big t=%0t\", $time);\n\
                     end\n\
                 endmodule\n",
            ),
            (
                "tiny.sv",
                "`timescale 1ns/1ps\n\
                 module tiny;\n\
                     initial begin\n\
                         #30 $display(\"tiny t=%0t\", $time);\n\
                     end\n\
                 endmodule\n",
            ),
            (
                "tb.sv",
                "module tb;\n\
                     big u_big();\n\
                     tiny u_tiny();\n\
                     initial begin\n\
                         #40 $display(\"tb t=%0t\", $time);\n\
                         $finish;\n\
                     end\n\
                 endmodule\n",
            ),
        ],
    )
    .expect("simulation should run");
    assert_eq!(stdout, "big t=30000\ntiny t=30000\ntb t=40000\n");
}

/// (d) `$unit` time scale (SV 3.14.2.3, decision F2-D2): a `timescale` directive does not set it.
/// Undeclared, the unit is 1ns, so the class's `#1.4` rounds to 1ns and `%t` is 11 ticks;
/// with `timeunit 1ns; timeprecision 1ps;` the same delay gives 11400 ticks.
#[test]
fn unit_scope_takes_only_declared_time_units() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let design = |unit_decl: &str| {
        format!(
            "{unit_decl}`timescale 10ns/10ns\n\
             class C;\n\
                 task automatic run();\n\
                     #1.4;\n\
                     $display(\"class t=%0.1f\", $realtime);\n\
                 endtask\n\
             endclass\n\
             module tb;\n\
                 C c;\n\
                 initial begin\n\
                     $printtimescale($unit);\n\
                     c = new;\n\
                     c.run();\n\
                     #1 $display(\"tb t=%0t r=%0.2f\", $realtime, $realtime);\n\
                     $finish;\n\
                 end\n\
             endmodule\n"
        )
    };
    let undeclared =
        run_design("unit_undeclared", &[("tb.sv", &design(""))]).expect("simulation should run");
    assert_eq!(
        undeclared,
        "Time scale of ($unit) is 1ns / 1ns\nclass t=1.0\ntb t=11 r=1.10\n"
    );
    let declared = run_design(
        "unit_declared",
        &[("tb.sv", &design("timeunit 1ns;\ntimeprecision 1ps;\n"))],
    )
    .expect("simulation should run");
    assert_eq!(
        declared,
        "Time scale of ($unit) is 1ns / 1ps\nclass t=1.4\ntb t=11400 r=1.14\n"
    );
}
