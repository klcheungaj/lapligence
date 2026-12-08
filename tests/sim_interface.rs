//! End-to-end simulator tests for interface / modport simulation.
//!
//! These tests temporarily change the process working directory, so the tests
//! run with the CWD pointed at a fresh temp dir (serialized through a mutex,
//! to avoid process-wide CWD races).

use crate::sim_harness;
use std::sync::Mutex;

static CWD_LOCK: Mutex<()> = Mutex::new(());

fn run_design(sv: &str, tag: &str) -> Result<String, String> {
    sim_harness::run_sim(sv, "top", tag)
}

/// Modport propagation in both directions: the master's per-port copy reaches the
/// interface through output links, the slave's copy through input links, and `top`
/// through the slave's always_comb. The master drives constants (no X arithmetic),
/// so the expected `dout=2a vout=1` settles at t=0 and is printed twice.
#[test]
fn sim_interface_modport_propagation() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let sv = r#"interface bus_if #(parameter int W = 8);
    logic [W-1:0] data;
    logic valid;
    modport master (output data, output valid);
    modport slave (input data, input valid);
endinterface

module ifc_master (bus_if.master m);
    always_comb begin
        m.data = 8'h2A;
        m.valid = 1;
    end
endmodule

module ifc_slave (bus_if.slave s, output logic [7:0] dout, output logic vout);
    always_comb begin
        dout = s.data;
        vout = s.valid;
    end
endmodule

module top;
    logic [7:0] dout;
    logic vout;
    bus_if #(.W(8)) u_bus();
    ifc_master u_m(.m(u_bus.master));
    ifc_slave u_s(.s(u_bus.slave), .dout(dout), .vout(vout));
    initial begin
        #1 $display("dout=%0h vout=%b", dout, vout);
        #5 $display("dout=%0h vout=%b", dout, vout);
        $finish;
    end
endmodule
"#;
    let stdout = run_design(sv, "modport").expect("modport design should run");
    assert_eq!(stdout, "dout=2a vout=1\ndout=2a vout=1\n");
}

/// Interface instance with an overridden width `#(.W(4))`: the master's 4-bit
/// constant `4'ha` propagates through the modport links and the slave's always_comb
/// to `top`, so the output prints `a` (not `2a`) with `vout=1`.
#[test]
fn sim_interface_param_width() {
    if !llg::sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let sv = r#"interface bus_if #(parameter int W = 4);
    logic [W-1:0] data;
    logic valid;
    modport master (output data, output valid);
    modport slave (input data, input valid);
endinterface

module ifc_master (bus_if.master m);
    always_comb begin
        m.data = 4'ha;
        m.valid = 1;
    end
endmodule

module ifc_slave (bus_if.slave s, output logic [3:0] dout, output logic vout);
    always_comb begin
        dout = s.data;
        vout = s.valid;
    end
endmodule

module top;
    logic [3:0] dout;
    logic vout;
    bus_if #(.W(4)) u_bus();
    ifc_master u_m(.m(u_bus.master));
    ifc_slave u_s(.s(u_bus.slave), .dout(dout), .vout(vout));
    initial begin
        #1 $display("dout=%0h vout=%b", dout, vout);
        $finish;
    end
endmodule
"#;
    let stdout = run_design(sv, "param_width").expect("param-width design should run");
    assert_eq!(stdout, "dout=a vout=1\n");
}
