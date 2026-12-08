//! End-to-end simulator tests for interface body processes: always/initial/
//! always_comb blocks declared inside an interface definition.
//!
//! Only the actual interface instance (`top.u_bus`) runs these processes; the
//! per-port copies (`top.u_cons.s`) are views kept in sync by the interface link
//! processes.
//!
//! These tests change the process working directory, so each runs in a fresh temp
//! dir while holding a mutex that serializes CWD changes.

use std::sync::Mutex;

use llg::core::compile;
use llg::sim;

static CWD_LOCK: Mutex<()> = Mutex::new(());

use crate::sim_harness;

/// Compile, codegen, build and run `sv` (top module `top`); returns stdout.
/// Asserts the codegen emitted no "interface body process skipped" warning.
fn run_design(sv: &str, tag: &str) -> Result<String, String> {
    sim_harness::with_temp_cwd(tag, |dir| {
        let src = dir.join(format!("{tag}.sv"));
        std::fs::write(&src, sv).map_err(|error| format!("write source: {error}"))?;
        let out = compile::compile(&compile::CompileOpts {
            files: vec![src.to_string_lossy().into_owned()],
            top: Some("top".to_string()),
            ..Default::default()
        })
        .map_err(|e| format!("compile: {e}"))?;
        if !out.ok() {
            return Err(format!("compile diagnostics: {:?}", out.diagnostics));
        }
        let db =
            llg::core::db::Db::from_slang(&out.snapshot).map_err(|error| format!("db: {error}"))?;
        let gen = sim::codegen::generate(&db).map_err(|e| format!("codegen: {e}"))?;
        assert!(
            !gen.warnings
                .iter()
                .any(|w| w.text().contains("interface body process skipped")),
            "interface body processes must not be skipped with a warning: {:?}",
            gen.warnings
        );
        let exe = sim::build::build_model_cmake(dir, &[("model.c", gen.model_c.as_str())])
            .map_err(|e| format!("cmake: {e}"))?;
        sim_harness::run_executable(&exe)
    })
}

/// (a) Clock generator inside an interface: the interface's `initial` and `always #5`
/// drive the clock, and a consumer's `slave(input clk)` copy counts posedges. The
/// displayed `cnt`/`clk` at t=10, 25 and 40 follow from the 10-unit period and the
/// same-time wake order.
#[test]
fn sim_iface_body_clock_gen() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let sv = r#"interface bus_if;
    logic clk;
    modport slave(input clk);
    initial clk = 0;
    always #5 clk = ~clk;
endinterface

module consumer(bus_if.slave s, output logic [3:0] cnt);
    initial cnt = 0;
    always @(posedge s.clk) begin
        cnt <= cnt + 1;
    end
endmodule

module top;
    logic [3:0] cnt;
    bus_if u_bus();
    consumer u_cons(.s(u_bus.slave), .cnt(cnt));
    initial begin
        #10 $display("%0t cnt=%0d clk=%b", $time, cnt, u_bus.clk);
        #15 $display("%0t cnt=%0d clk=%b", $time, cnt, u_bus.clk);
        #15 $display("%0t cnt=%0d clk=%b", $time, cnt, u_bus.clk);
        $finish;
    end
endmodule
"#;
    let stdout = run_design(sv, "clock_gen").expect("clock-gen design should run");
    assert_eq!(
        stdout,
        "10000 cnt=1 clk=1\n25000 cnt=2 clk=0\n40000 cnt=4 clk=1\n"
    );
}

/// (b) Combinational logic inside an interface: the interface's `always_comb` drives
/// `data`, which a consumer's `slave(input data)` modport forwards to a plain output
/// port. The modport direction is from the connected module's view (LRM 25.5, as in
/// `tests/sim_interface.rs`).
#[test]
fn sim_iface_body_comb_data() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let sv = r#"interface bus_if;
    logic [7:0] data;
    modport slave(input data);
    always_comb data = 8'h2A;
endinterface

module consumer(bus_if.slave s, output logic [7:0] dout);
    always_comb dout = s.data;
endmodule

module top;
    logic [7:0] dout;
    bus_if u_bus();
    consumer u_cons(.s(u_bus.slave), .dout(dout));
    initial begin
        #1 $display("dout=%0h", dout);
        $finish;
    end
endmodule
"#;
    let stdout = run_design(sv, "comb_data").expect("comb-data design should run");
    assert_eq!(stdout, "dout=2a\n");
}

/// (c) `initial` block inside an interface: it drives `rst` to 1 at t=0, and a
/// consumer reads it through a `slave(input rst)` modport, so the value is 1 from t=0.
#[test]
fn sim_iface_body_initial() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let sv = r#"interface bus_if;
    logic rst;
    modport slave(input rst);
    initial rst = 1'b1;
endinterface

module consumer(bus_if.slave s, output logic r);
    always_comb r = s.rst;
endmodule

module top;
    logic r;
    bus_if u_bus();
    consumer u_cons(.s(u_bus.slave), .r(r));
    initial begin
        #1 $display("rst=%b", r);
        $finish;
    end
endmodule
"#;
    let stdout = run_design(sv, "initial").expect("initial design should run");
    assert_eq!(stdout, "rst=1\n");
}
