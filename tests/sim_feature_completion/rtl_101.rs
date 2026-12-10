use super::{sim_cli, sim_harness};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

const SUITE: &str = "feature_completion/rtl_101";

#[test]
fn record_member_arrays_beyond_the_dense_threshold_are_columns() {
    let expected = include_str!("../fixtures/sim/feature_completion/rtl_101/member_columns.out");
    sim_cli::run_case(SUITE, "member_columns", expected, "", &[]);
    sim_cli::run_case_backend_parity(SUITE, "member_columns", expected, &[], &[]);
    sim_cli::run_case_after_db_drop(SUITE, "member_columns", expected);
}

#[test]
fn records_beyond_the_packed_limit_move_as_values() {
    let expected = include_str!("../fixtures/sim/feature_completion/rtl_101/oversized_values.out");
    sim_cli::run_case(SUITE, "oversized_values", expected, "", &[]);
    sim_cli::run_case_backend_parity(SUITE, "oversized_values", expected, &[], &[]);
    sim_cli::run_case_after_db_drop(SUITE, "oversized_values", expected);
}

#[test]
fn tagged_unions_beyond_the_packed_limit_move_as_values() {
    let expected = include_str!("../fixtures/sim/feature_completion/rtl_101/tagged_columns.out");
    sim_cli::run_case(SUITE, "tagged_columns", expected, "", &[]);
    sim_cli::run_case_backend_parity(SUITE, "tagged_columns", expected, &[], &[]);
    sim_cli::run_case_after_db_drop(SUITE, "tagged_columns", expected);
}

#[test]
fn column_records_match_structure_patterns() {
    let expected = include_str!("../fixtures/sim/feature_completion/rtl_101/record_patterns.out");
    sim_cli::run_case(SUITE, "record_patterns", expected, "", &[]);
    sim_cli::run_case_backend_parity(SUITE, "record_patterns", expected, &[], &[]);
    sim_cli::run_case_after_db_drop(SUITE, "record_patterns", expected);
}

#[test]
fn inactive_column_union_members_report_runtime_errors() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sim/feature_completion/rtl_101/tagged_inactive.sv");
    let location = sim_harness::file_name(&source);
    let expected_stderr = format!(
        "ERROR: {location}:10:23: [SIM-009] access to inactive tagged-union member w\n\
         ERROR: {location}:11:5: [SIM-009] access to inactive tagged-union member w\n\
         INFO: [SIM-000] 2 error(s), 0 warning(s)\n"
    );
    sim_cli::run_case_checked_matrix(SUITE, "tagged_inactive", &[], &|label, output| {
        assert_eq!(output.status.code(), Some(1), "{label}: {output:?}");
        // The guarded read yields X and the guarded write leaves the active
        // member unchanged.
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "A x\nB 4\n",
            "{label}"
        );
        assert_eq!(
            sim_harness::strip_lint_reports(&output.stderr),
            expected_stderr,
            "{label}"
        );
    });
}

#[test]
fn generated_model_scales_with_the_declaration() {
    let expected = "5a 3 x\n";
    sim_cli::run_case(SUITE, "scale_65537", expected, "", &[]);
    sim_cli::run_case(SUITE, "scale_1048576", expected, "", &[]);
    sim_cli::run_case_backend_parity(SUITE, "scale_1048576", expected, &[], &[]);
    for optimized in [false, true] {
        let mut sizes = Vec::new();
        for fixture in ["scale_65537", "scale_1048576"] {
            let directory = sim_harness::TempDir::new("rtl101-scale").expect("scratch");
            let source = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
                "tests/fixtures/sim/feature_completion/rtl_101/{fixture}.sv"
            ));
            let mut command = Command::new(env!("CARGO_BIN_EXE_llg"));
            command
                .arg(source)
                .args(["--top", "tb", "--gen-only", "--out-dir"]);
            command.arg(directory.path());
            if !optimized {
                command.arg("--no-opt");
            }
            let output = sim_harness::run_command(&mut command, Duration::from_secs(120))
                .expect("generate column-record model");
            assert!(output.status.success(), "{output:?}");
            let model = std::fs::read_to_string(directory.path().join("sim/tb/model.c"))
                .expect("model source");
            sizes.push(model.len());
        }
        // A per-cell layout grows with the member extent; columns differ
        // only in the spelled bounds.
        assert!(sizes.iter().all(|size| *size < 100_000), "{sizes:?}");
        assert!(sizes[0].abs_diff(sizes[1]) < 256, "{sizes:?}");
    }
}

#[test]
fn whole_values_bind_and_record_results_compare() {
    // `x.tag` of the bound copy of `r` (tag 3).
    sim_cli::run_case(SUITE, "whole_binding", "3\n", "", &[]);
    // `t` is equal and every `w` cell is X, so equality is unknown.
    sim_cli::run_case(SUITE, "record_result_operand", "x\n", "", &[]);
}

#[test]
fn neg_column_record_single_writer() {
    sim_cli::reject_case(
        SUITE,
        "neg_continuous_member_write",
        "variable storage `tb.q.a` has both a continuous assignment",
    );
    sim_cli::reject_case(
        SUITE,
        "neg_output_port_member_write",
        "variable storage `tb.q.w` has both a continuous assignment",
    );
}

/// `model.c` of `source`, generated with `arguments`.
fn generated_model(source: &str, arguments: &[&str]) -> String {
    let directory = sim_harness::TempDir::new("record_choice").expect("scratch directory");
    std::fs::write(directory.path().join("t.sv"), source).expect("write source");
    let output = sim_harness::run_command(
        Command::new(env!("CARGO_BIN_EXE_llg"))
            .current_dir(directory.path())
            .args(["--gen-only", "--top", "tb", "--out-dir", "out"])
            .args(arguments)
            .arg("t.sv"),
        Duration::from_secs(60),
    )
    .expect("run llg");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(directory.path().join("out/sim/tb/model.c")).expect("read model")
}

fn selected_record(member: &str, size: usize, select: &str) -> String {
    format!(
        "module tb;
  typedef struct {{ {member} int a[{size}]; }} r_t;
  r_t r;
  int k = 3, y;
  initial begin
    r.a[{select}] = 7;
    y = r.a[{select}];
    $display(\"%0d\", y);
    $finish(0);
  end
endmodule
"
    )
}

#[test]
fn selected_member_arrays_below_the_dense_threshold_match_the_leaf_form() {
    let expected = include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_columns.out");
    sim_cli::run_case(SUITE, "chosen_columns", expected, "", &[]);
    sim_cli::run_case_backend_parity(SUITE, "chosen_columns", expected, &[], &[]);
}

#[test]
fn whole_values_of_chosen_columns_match_the_leaf_form() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_whole_values.out");
    sim_cli::run_case(SUITE, "chosen_whole_values", expected, "", &[]);
    sim_cli::run_case_backend_parity(SUITE, "chosen_whole_values", expected, &[], &[]);
}

#[test]
fn cell_writes_reach_every_reader_of_the_contents_marker() {
    let expected = include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_observers.out");
    sim_cli::run_case(SUITE, "chosen_observers", expected, "", &[]);
    sim_cli::run_case_backend_parity(SUITE, "chosen_observers", expected, &[], &[]);
}

#[test]
fn sampled_values_of_cells_match_the_leaf_form() {
    let expected = include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_sampled.out");
    sim_cli::run_case(SUITE, "chosen_sampled", expected, "", &[]);
    sim_cli::run_case_backend_parity(SUITE, "chosen_sampled", expected, &["-D", "N=8"], &[]);
    let model = generated_model(
        include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_sampled.sv"),
        &[],
    );
    for array in ["G_cI_tbZprZpa", "G_cI_tbZpuZpa"] {
        assert!(
            model.contains(&format!("llg_fixed_array_sampled(&{array});")),
            "{model}"
        );
    }
    assert!(
        !model.contains("llg_fixed_array_sampled(&G_cI_tbZpqZpa);"),
        "{model}"
    );
}

#[test]
fn native_values_carry_records_of_the_column_form() {
    let source = include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_native.sv");
    let expected = include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_native.out");
    sim_cli::run_case(SUITE, "chosen_native", expected, "", &[]);
    sim_cli::run_case_backend_parity(SUITE, "chosen_native", expected, &["-D", "N=8"], &[]);
    let model = generated_model(source, &[]);
    assert!(model.contains("llg_fixed_array_items_store("), "{model}");
    assert!(model.contains("llg_fixed_array_items_source("), "{model}");
}

/// Ports, nets, dense arrays, initializers, mailboxes, queues, `matches` and
/// separate writers of one member.
#[test]
fn records_of_the_column_form_cross_the_design_structure() {
    let expected = include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_structure.out");
    sim_cli::run_case_backend_parity(SUITE, "chosen_structure", expected, &[], &[]);
}

/// An element holding native members binds by address.
#[test]
fn ref_formals_bind_elements_with_native_members() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_element_ref.out");
    sim_cli::run_case_backend_parity(SUITE, "chosen_element_ref", expected, &[], &[]);
}

#[test]
fn record_elements_of_a_column_project_and_move_as_values() {
    let expected = include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_elements.out");
    sim_cli::run_case_backend_parity(SUITE, "chosen_elements", expected, &[], &[]);
}

#[test]
fn ref_formals_alias_records_of_the_column_form() {
    let expected = include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_ref.out");
    sim_cli::run_case(SUITE, "chosen_ref", expected, "", &[]);
    sim_cli::run_case_backend_parity(SUITE, "chosen_ref", expected, &["-D", "N=8"], &[]);
}

#[test]
fn only_an_unread_contents_marker_is_left_out() {
    let model = generated_model(
        include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_observers.sv"),
        &[],
    );
    // The marker an array is started with: long C names are shortened, so
    // the argument names it rather than the array's own name.
    let marker = |name: &str| {
        let line = model
            .lines()
            .find(|line| line.contains(&format!("llg_fixed_array_init(&{name},")))
            .unwrap_or_else(|| panic!("{name} is not started:\n{model}"));
        let argument = line.rsplit(", ").next().unwrap().trim_end_matches(");");
        argument.strip_prefix('&').map(str::to_owned)
    };
    for quiet in ["G_cI_tbZpu1ZpquietZpa", "G_cI_tbZpu2ZpquietZpa"] {
        assert!(
            marker(quiet).is_none()
                && !model.contains(&format!("static sv4_t {quiet}_llg_content")),
            "{model}"
        );
    }
    for read in [
        "G_cI_tbZptZpa",
        "G_cI_tbZpwZpa",
        "G_cI_tbZpu1ZprZpa",
        "G_cI_tbZpu2ZprZpa",
    ] {
        let name = marker(read).unwrap_or_else(|| panic!("{read} keeps no marker:\n{model}"));
        assert!(
            model.contains(&format!("static sv4_t {name} = SV4_EMPTY;")),
            "{model}"
        );
    }
}

#[test]
fn whole_operands_of_column_records_need_no_image() {
    let model = generated_model(
        "module tb;
  typedef struct { byte t; int a[5000]; } r_t;
  r_t r, q;
  initial begin
    q = r;
    $display(\"%b\", q == r);
    $finish(0);
  end
endmodule
",
        &[],
    );
    let scratch = "llg_value_scope_begin_object(sizeof(llg_fixed_array_t)";
    assert!(!model.contains(scratch), "{model}");
}

#[test]
fn dense_copies_and_patterns_keep_the_column_form() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_dense_source.out");
    sim_cli::run_case(SUITE, "chosen_dense_source", expected, "", &[]);
    sim_cli::run_case_backend_parity(SUITE, "chosen_dense_source", expected, &[], &[]);
    let model = generated_model(
        include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_dense_source.sv"),
        &[],
    );
    assert!(model.contains("llg_fixed_array_cell("), "{model}");
}

#[test]
fn selections_of_member_arrays_do_not_grow_with_the_array() {
    let lines = |member: &str, size: usize, select: &str| {
        generated_model(&selected_record(member, size, select), &[])
            .lines()
            .count()
    };
    // A run-time index, in a record with a native member and in a fixed one.
    assert_eq!(lines("string s;", 64, "k"), lines("string s;", 4000, "k"));
    assert_eq!(lines("byte s;", 64, "k"), lines("byte s;", 4000, "k"));
    // A fixed record flattens on a constant select as well.
    assert_eq!(lines("byte s;", 64, "2"), lines("byte s;", 4000, "2"));
}

/// The size of a member array alone selects the form: nothing else does.
#[test]
fn member_array_size_selects_the_column_form() {
    let column = "llg_fixed_array_cell(";
    let run_time = selected_record("string s;", 64, "k");
    assert!(generated_model(&run_time, &[]).contains(column));
    let constant = selected_record("string s;", 16, "2");
    assert!(generated_model(&constant, &[]).contains(column));
    // A catalog shows the leaves of a column record.
    assert!(generated_model(&run_time, &["--vpi"]).contains(column));
    // Below the minimum a chain of comparisons stays.
    let small = selected_record("string s;", 15, "k");
    assert!(!generated_model(&small, &[]).contains(column));
}

#[test]
fn a_vpi_application_sees_the_objects_of_the_leaf_form() {
    let directory = sim_harness::TempDir::new("rtl101-vpi").expect("temporary directory");
    let archive = super::sim_041::static_archive(SUITE, &directory, "chosen_vpi", &[]);
    sim_cli::run_case_backend_parity(
        SUITE,
        "chosen_vpi",
        include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_vpi.out"),
        &[
            "--define-system-task",
            "task $chosen_vpi()",
            "--dpi-lib",
            archive.as_str(),
        ],
        &[],
    );
    let model = generated_model(
        include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_vpi.sv"),
        &["--vpi", "--define-system-task", "task $chosen_vpi()"],
    );
    assert!(model.contains("LLG_VPI_OBJ_FIXED_CELL"), "{model}");
}

#[test]
fn toggle_coverage_counts_the_same_entities() {
    let expected = include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_toggle.out");
    sim_cli::run_case(SUITE, "chosen_toggle", expected, "", &[]);
    let model = generated_model(
        include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_toggle.sv"),
        &[],
    );
    assert!(model.contains("llg_fixed_array_cell("), "{model}");
}

#[test]
fn chosen_columns_dump_under_their_leaf_names() {
    let names = |size: usize| {
        let directory = sim_harness::TempDir::new("record_wave").expect("scratch directory");
        let source = format!(
            "module tb;
  typedef struct {{ logic [1:0] z; int c[2]; }} in_t;
  typedef struct {{ logic [3:0] x; int a[{size}]; in_t i; }} r_t;
  r_t r;
  int k = 1;
  initial begin
    #1 r.a[k] = 7;
    r.x = 2;
    r.i.z = 1;
    r.i.c[1] = 1;
    #1 $finish(0);
  end
endmodule
"
        );
        std::fs::write(directory.path().join("t.sv"), source).expect("write source");
        let output = sim_harness::run_command(
            Command::new(env!("CARGO_BIN_EXE_llg"))
                .current_dir(directory.path())
                .args(["--top", "tb", "--wave", "t.vcd", "--out-dir", "out", "t.sv"]),
            Duration::from_secs(120),
        )
        .expect("run llg");
        assert!(output.status.success(), "{output:?}");
        let dump = std::fs::read_to_string(directory.path().join("t.vcd")).expect("read dump");
        dump.lines()
            .filter(|line| line.starts_with("$var"))
            .filter_map(|line| line.split_whitespace().nth(4).map(str::to_owned))
            .collect::<Vec<_>>()
    };
    let names = names(16);
    assert!(names.iter().any(|name| name == "x"), "{names:?}");
    assert!(names.iter().any(|name| name == "a__i15"), "{names:?}");
    assert!(names.iter().any(|name| name == "i__z"), "{names:?}");
    assert!(names.iter().any(|name| name == "i__c__i1"), "{names:?}");
    assert!(!names.iter().any(|name| name.contains("$5B")), "{names:?}");
}

#[test]
fn a_constant_cell_of_a_column_wakes_only_on_that_cell() {
    let model = generated_model(
        "module tb;
  typedef struct { logic [7:0] t; int a[5000]; } r_t;
  r_t r;
  int y;
  always_comb y = r.a[3];
  initial begin r.a[4] = 1; $finish(0); end
endmodule
",
        &[],
    );
    let waits = model
        .lines()
        .filter(|line| line.contains("llg_arm_event_dependencies"))
        .collect::<Vec<_>>();
    assert!(!waits.is_empty(), "{model}");
    assert!(
        waits.iter().all(|line| !line.contains("_llg_contents_dep")),
        "{waits:?}"
    );
}

/// Writers of different bits of one member do not conflict.
#[test]
fn writers_of_different_bits_of_a_column_cell_do_not_conflict() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_part_writers.out");
    sim_cli::run_case_backend_parity(SUITE, "chosen_part_writers", expected, &[], &[]);
}

/// One body serves every cell, and writes reach the cell while it waits.
#[test]
fn ref_formals_bind_one_image_of_a_column_cell() {
    let expected = include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_cell_ref.out");
    sim_cli::run_case_backend_parity(SUITE, "chosen_cell_ref", expected, &[], &[]);
}

/// String, handle, real and record elements beside packed arrays, through
/// every owner and transfer: no shape keeps a cell per leaf at the minimum size.
#[test]
fn member_arrays_without_a_packed_column_are_one_container_or_column() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_native_members.out");
    sim_cli::run_case(SUITE, "chosen_native_members", expected, "", &[]);
}

#[test]
fn member_arrays_without_a_packed_column_work_in_every_declaration() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_block_records.out");
    sim_cli::run_case(SUITE, "chosen_block_records", expected, "", &[]);
}

#[test]
fn constant_cells_of_strings_handles_and_records_keep_the_invalid_index_rules() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_constant_cells.out");
    sim_cli::run_case(SUITE, "chosen_constant_cells", expected, "", &[]);
    sim_cli::run_case_backend_parity(SUITE, "chosen_constant_cells", expected, &[], &[]);
}

#[test]
fn whole_elements_with_member_arrays_compare_in_every_container() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_element_compare.out");
    sim_cli::run_case(SUITE, "chosen_element_compare", expected, "", &[]);
    sim_cli::run_case_backend_parity(SUITE, "chosen_element_compare", expected, &[], &[]);
}

#[test]
fn a_real_column_copy_writes_what_differs() {
    let expected = include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_real_copy.out");
    sim_cli::run_case(SUITE, "chosen_real_copy", expected, "", &[]);
    sim_cli::run_case_backend_parity(SUITE, "chosen_real_copy", expected, &[], &[]);
}

/// A select of a string member array is one lookup, and packed and real cells
/// beside it keep their dump names.
#[test]
fn a_record_with_a_string_array_selects_flat_and_dumps_its_cells() {
    let directory = sim_harness::TempDir::new("rtl101-native-wave").expect("temporary directory");
    std::fs::write(
        directory.path().join("t.sv"),
        "module tb;
  typedef struct { int a [16]; real d [16]; string s [16]; int k; } r_t;
  r_t r;
  int i = 3;
  initial begin
    r.a[i] = 7; r.d[i] = 1.5; r.s[i] = \"x\"; r.k = 3;
    #1 $display(\"%0d %f %s %0d\", r.a[i], r.d[i], r.s[i], r.k);
  end
endmodule
",
    )
    .expect("write source");
    let output = sim_harness::run_command(
        Command::new(env!("CARGO_BIN_EXE_llg"))
            .current_dir(directory.path())
            .args(["--top", "tb", "--wave", "t.vcd", "--out-dir", "out", "t.sv"]),
        Duration::from_secs(120),
    )
    .expect("run llg");
    assert!(output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("7 1.500000 x 3"),
        "{output:?}"
    );
    let dump = std::fs::read_to_string(directory.path().join("t.vcd")).expect("read dump");
    let names = dump
        .lines()
        .filter(|line| line.starts_with("$var"))
        .filter_map(|line| line.split_whitespace().nth(4))
        .collect::<Vec<_>>();
    for name in ["a__i15", "d__i15", "k"] {
        assert!(names.contains(&name), "{names:?}");
    }
    let model = std::fs::read_to_string(directory.path().join("out/sim/tb/model.c"))
        .expect("read generated model");
    assert!(
        !model.contains("s__i15"),
        "one container, not a leaf per cell"
    );
}

/// A run-time select, a whole copy and a whole compare of member columns
/// beside native members cost the same code at any size.
#[test]
fn a_member_column_stays_flat_beside_native_members() {
    let model = |cells: usize| {
        generated_model(
            &format!(
                "module tb;
  typedef struct {{ real a[{cells}]; int b[{cells}]; string t[{cells}]; }} r_t;
  r_t r, q;
  int k = 1, y;
  real x;
  initial begin
    x = r.a[k]; y = r.b[k]; r.a[k] = 1.5; r.b[k] = 2;
    q = r;
    $display(\"%0d %0d\", q == r, q.a == r.a);
  end
endmodule
"
            ),
            &[],
        )
    };
    let (small, large) = (model(16).lines().count(), model(4095).lines().count());
    assert!(large <= small + 16, "{small} lines become {large}");
}

/// Member arrays as `inside` sets, structured fills and nested records.
#[test]
fn nested_records_and_sets_of_the_column_form() {
    let expected = include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_nested.out");
    sim_cli::run_case_backend_parity(SUITE, "chosen_nested", expected, &[], &[]);
}

/// A record written through an event control or a delay keeps the value and
/// the target of the issue, in every storage form (SV 4.9.4, 9.4.5).
#[test]
fn timed_nonblocking_writes_of_records_wait_for_their_control() {
    let expected = include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_event_nba.out");
    sim_cli::run_case_backend_parity(SUITE, "chosen_event_nba", expected, &[], &[]);
    let expected =
        include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_event_nba_native.out");
    sim_cli::run_case_backend_parity(SUITE, "chosen_event_nba_native", expected, &[], &[]);
}

/// A task waiting on a record element bound at run time wakes for that element
/// alone, whichever way the record is stored (SV 9.4.2, 13.5.2).
#[test]
fn a_waited_record_element_wakes_for_itself() {
    let expected = include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_ref_wait.out");
    sim_cli::run_case_backend_parity(SUITE, "chosen_ref_wait", expected, &[], &[]);
    sim_cli::run_case_backend_parity(SUITE, "chosen_ref_wait", expected, &["-D", "N=4"], &[]);
    sim_cli::run_case_backend_parity(SUITE, "chosen_ref_wait", expected, &["-D", "N=5000"], &[]);
}

/// Records with columns as elements of nested associative arrays.
#[test]
fn a_record_call_fills_elements_and_members_of_the_leaf_form() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_call_source.out");
    sim_cli::run_case_backend_parity(SUITE, "chosen_call_source", expected, &[], &[]);
    sim_cli::run_case_backend_parity(SUITE, "chosen_call_source", expected, &["-D", "N=4"], &[]);
}

#[test]
fn nested_associative_elements_hold_records_of_the_column_form() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/rtl_101/chosen_nested_assoc.out");
    sim_cli::run_case_backend_parity(SUITE, "chosen_nested_assoc", expected, &[], &[]);
    sim_cli::run_case_backend_parity(SUITE, "chosen_nested_assoc", expected, &["-D", "N=6"], &[]);
}
