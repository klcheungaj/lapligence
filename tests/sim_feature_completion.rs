//! Feature completion acceptance: explicit task modules and independent fixture oracles.

#[path = "support/c_compiler.rs"]
mod c_compiler;
#[path = "support/comb_members.rs"]
mod comb_members;
#[path = "support/fuzz.rs"]
mod fuzz;
#[path = "support/sim_cli.rs"]
mod sim_cli;
#[path = "support/sim.rs"]
mod sim_harness;
#[path = "support/vcd.rs"]
mod vcd;
#[path = "support/vpi_catalog.rs"]
mod vpi_catalog;

#[path = "sim_feature_completion/adv_002.rs"]
mod adv_002;

#[path = "sim_feature_completion/adv_003.rs"]
mod adv_003;

#[path = "sim_feature_completion/adv_005.rs"]
mod adv_005;

#[path = "sim_feature_completion/adv_007.rs"]
mod adv_007;

#[path = "sim_feature_completion/adv_008.rs"]
mod adv_008;

#[path = "sim_feature_completion/adv_009.rs"]
mod adv_009;

#[path = "sim_feature_completion/adv_010.rs"]
mod adv_010;

#[path = "sim_feature_completion/adv_011.rs"]
mod adv_011;

#[path = "sim_feature_completion/adv_012.rs"]
mod adv_012;

#[path = "sim_feature_completion/adv_013.rs"]
mod adv_013;

#[path = "sim_feature_completion/adv_014.rs"]
mod adv_014;

#[path = "sim_feature_completion/adv_015.rs"]
mod adv_015;

#[path = "sim_feature_completion/adv_016.rs"]
mod adv_016;

#[path = "sim_feature_completion/adv_017.rs"]
mod adv_017;

#[path = "sim_feature_completion/adv_018.rs"]
mod adv_018;

#[path = "sim_feature_completion/adv_019.rs"]
mod adv_019;

#[path = "sim_feature_completion/adv_020.rs"]
mod adv_020;

#[path = "sim_feature_completion/adv_026.rs"]
mod adv_026;

#[path = "sim_feature_completion/adv_030.rs"]
mod adv_030;

#[path = "sim_feature_completion/adv_032.rs"]
mod adv_032;

#[path = "sim_feature_completion/fin_002.rs"]
mod fin_002;

#[path = "sim_feature_completion/fin_002b.rs"]
mod fin_002b;

#[path = "sim_feature_completion/fin_002d.rs"]
mod fin_002d;

#[path = "sim_feature_completion/fin_002e.rs"]
mod fin_002e;

#[path = "sim_feature_completion/fin_002f.rs"]
mod fin_002f;

#[path = "sim_feature_completion/fnd_003.rs"]
mod fnd_003;

#[path = "sim_feature_completion/sim_003.rs"]
mod sim_003;

#[path = "sim_feature_completion/sim_004.rs"]
mod sim_004;

#[path = "sim_feature_completion/sim_005.rs"]
mod sim_005;

#[path = "sim_feature_completion/sim_006.rs"]
mod sim_006;

#[path = "sim_feature_completion/sim_007.rs"]
mod sim_007;

#[path = "sim_feature_completion/sim_008.rs"]
mod sim_008;
#[path = "sim_feature_completion/sim_009.rs"]
mod sim_009;
#[path = "sim_feature_completion/sim_010.rs"]
mod sim_010;
#[path = "sim_feature_completion/sim_015.rs"]
mod sim_015;
#[path = "sim_feature_completion/sim_016.rs"]
mod sim_016;
#[path = "sim_feature_completion/sim_017.rs"]
mod sim_017;
#[path = "sim_feature_completion/sim_018.rs"]
mod sim_018;
#[path = "sim_feature_completion/sim_019.rs"]
mod sim_019;

#[path = "sim_feature_completion/sim_020.rs"]
mod sim_020;

#[path = "sim_feature_completion/sim_021.rs"]
mod sim_021;

#[path = "sim_feature_completion/sim_024.rs"]
mod sim_024;
#[path = "sim_feature_completion/sim_025.rs"]
mod sim_025;
#[path = "sim_feature_completion/sim_026.rs"]
mod sim_026;

#[path = "sim_feature_completion/sim_027.rs"]
mod sim_027;

#[path = "sim_feature_completion/sim_012.rs"]
mod sim_012;

#[path = "sim_feature_completion/sim_011.rs"]
mod sim_011;

#[path = "sim_feature_completion/sim_013.rs"]
mod sim_013;

#[path = "sim_feature_completion/sim_014.rs"]
mod sim_014;

#[path = "sim_feature_completion/sim_022.rs"]
mod sim_022;

#[path = "sim_feature_completion/sim_023.rs"]
mod sim_023;

#[path = "sim_feature_completion/sim_028.rs"]
mod sim_028;

#[path = "sim_feature_completion/sim_029.rs"]
mod sim_029;

#[path = "sim_feature_completion/sim_030.rs"]
mod sim_030;

#[path = "sim_feature_completion/sim_031.rs"]
mod sim_031;

#[path = "sim_feature_completion/sim_032.rs"]
mod sim_032;

#[path = "sim_feature_completion/sim_033.rs"]
mod sim_033;

#[path = "sim_feature_completion/sim_034.rs"]
mod sim_034;

#[path = "sim_feature_completion/sim_035.rs"]
mod sim_035;

#[path = "sim_feature_completion/sim_036.rs"]
mod sim_036;

#[path = "sim_feature_completion/sim_037.rs"]
mod sim_037;

#[path = "sim_feature_completion/sim_038.rs"]
mod sim_038;

#[path = "sim_feature_completion/sim_039.rs"]
mod sim_039;

#[path = "sim_feature_completion/ki_cond_containers.rs"]
mod ki_cond_containers;

#[path = "sim_feature_completion/ki_dynamic_select_prefix.rs"]
mod ki_dynamic_select_prefix;

#[path = "sim_feature_completion/ki_packed_range.rs"]
mod ki_packed_range;

#[path = "sim_feature_completion/ki_pattern_rows.rs"]
mod ki_pattern_rows;

#[path = "sim_feature_completion/ki_select_bugs.rs"]
mod ki_select_bugs;

#[path = "sim_feature_completion/ki_small_record_selects.rs"]
mod ki_small_record_selects;

#[path = "sim_feature_completion/ki_lrm_audit_b.rs"]
mod ki_lrm_audit_b;
#[path = "sim_feature_completion/ki_uvm_cast.rs"]
mod ki_uvm_cast;
#[path = "sim_feature_completion/ki_uvm_run.rs"]
mod ki_uvm_run;

#[path = "sim_feature_completion/rtl_001.rs"]
mod rtl_001;

#[path = "sim_feature_completion/rtl_002.rs"]
mod rtl_002;

#[path = "sim_feature_completion/rtl_002b.rs"]
mod rtl_002b;

#[path = "sim_feature_completion/rtl_003.rs"]
mod rtl_003;

#[path = "sim_feature_completion/rtl_004.rs"]
mod rtl_004;

#[path = "sim_feature_completion/rtl_005.rs"]
mod rtl_005;

#[path = "sim_feature_completion/rtl_006.rs"]
mod rtl_006;

#[path = "sim_feature_completion/rtl_007.rs"]
mod rtl_007;

#[path = "sim_feature_completion/rtl_007b.rs"]
mod rtl_007b;

#[path = "sim_feature_completion/rtl_008.rs"]
mod rtl_008;

#[path = "sim_feature_completion/rtl_009.rs"]
mod rtl_009;

#[path = "sim_feature_completion/rtl_010.rs"]
mod rtl_010;

#[path = "sim_feature_completion/rtl_011.rs"]
mod rtl_011;

#[path = "sim_feature_completion/rtl_012.rs"]
mod rtl_012;

#[path = "sim_feature_completion/rtl_013.rs"]
mod rtl_013;

#[path = "sim_feature_completion/rtl_014.rs"]
mod rtl_014;

#[path = "sim_feature_completion/rtl_015.rs"]
mod rtl_015;

#[path = "sim_feature_completion/rtl_016.rs"]
mod rtl_016;

#[path = "sim_feature_completion/rtl_017.rs"]
mod rtl_017;

#[path = "sim_feature_completion/rtl_018.rs"]
mod rtl_018;

#[path = "sim_feature_completion/rtl_019.rs"]
mod rtl_019;

#[path = "sim_feature_completion/rtl_020.rs"]
mod rtl_020;

#[path = "sim_feature_completion/rtl_099.rs"]
mod rtl_099;

#[path = "sim_feature_completion/rtl_101.rs"]
mod rtl_101;

#[path = "sim_feature_completion/rtl_101b.rs"]
mod rtl_101b;

#[path = "sim_feature_completion/rtl_102.rs"]
mod rtl_102;

#[path = "sim_feature_completion/rtl_103.rs"]
mod rtl_103;

#[path = "sim_feature_completion/rtl_104.rs"]
mod rtl_104;

#[path = "sim_feature_completion/rtl_105.rs"]
mod rtl_105;

#[path = "sim_feature_completion/rtl_106.rs"]
mod rtl_106;

#[path = "sim_feature_completion/sim_001.rs"]
mod sim_001;

#[path = "sim_feature_completion/sim_002.rs"]
mod sim_002;

#[path = "sim_feature_completion/sim_040.rs"]
mod sim_040;

#[path = "sim_feature_completion/sim_041.rs"]
mod sim_041;

#[path = "sim_feature_completion/sim_042.rs"]
mod sim_042;

#[path = "sim_feature_completion/sim_043.rs"]
mod sim_043;

#[path = "sim_feature_completion/sim_044.rs"]
mod sim_044;

#[path = "sim_feature_completion/sim_045.rs"]
mod sim_045;

#[path = "sim_feature_completion/sim_046.rs"]
mod sim_046;
#[path = "sim_feature_completion/sim_047.rs"]
mod sim_047;

#[path = "sim_feature_completion/sim_099.rs"]
mod sim_099;

#[path = "sim_feature_completion/ki_elab_tasks.rs"]
mod ki_elab_tasks;
#[path = "sim_feature_completion/ki_typename_resolved.rs"]
mod ki_typename_resolved;
#[path = "sim_feature_completion/ki_unread_tables.rs"]
mod ki_unread_tables;

#[path = "sim_feature_completion/ki_audit.rs"]
mod ki_audit;

#[path = "sim_feature_completion/ki_class_defects.rs"]
mod ki_class_defects;

#[path = "sim_feature_completion/ki_fp_contract.rs"]
mod ki_fp_contract;

#[path = "sim_feature_completion/ki_rand_feed.rs"]
mod ki_rand_feed;

#[path = "sim_feature_completion/ki_record_shapes.rs"]
mod ki_record_shapes;

#[path = "sim_feature_completion/ki_static_init_errors.rs"]
mod ki_static_init_errors;

#[path = "sim_feature_completion/ki_event_updates.rs"]
mod ki_event_updates;

#[path = "sim_feature_completion/ki_fork_order.rs"]
mod ki_fork_order;

#[path = "sim_feature_completion/ki_handle_updates.rs"]
mod ki_handle_updates;

#[path = "sim_feature_completion/ki_located_updates.rs"]
mod ki_located_updates;

#[path = "sim_feature_completion/ki_static_members.rs"]
mod ki_static_members;

#[path = "sim_feature_completion/ki_fixed_view_ranges.rs"]
mod ki_fixed_view_ranges;

#[path = "sim_feature_completion/ki_class_array_values.rs"]
mod ki_class_array_values;

#[path = "sim_feature_completion/ki_event_initializers.rs"]
mod ki_event_initializers;

#[path = "sim_feature_completion/ki_nested_event_containers.rs"]
mod ki_nested_event_containers;

#[path = "sim_feature_completion/ki_block_activation_locals.rs"]
mod ki_block_activation_locals;

#[path = "sim_feature_completion/ki_foreach_fork_capture.rs"]
mod ki_foreach_fork_capture;

#[path = "sim_feature_completion/ki_initializer_order.rs"]
mod ki_initializer_order;

#[path = "sim_feature_completion/ki_untaken_generate.rs"]
mod ki_untaken_generate;

#[path = "sim_feature_completion/ki_bits_of_strings.rs"]
mod ki_bits_of_strings;
#[path = "sim_feature_completion/ki_block_parameters.rs"]
mod ki_block_parameters;
#[path = "sim_feature_completion/ki_unpacked_parameters.rs"]
mod ki_unpacked_parameters;
#[path = "sim_feature_completion/ki_vpi_string_parameters.rs"]
mod ki_vpi_string_parameters;

#[path = "sim_feature_completion/ki_timescale_option.rs"]
mod ki_timescale_option;

#[path = "sim_feature_completion/ki_illegal_port_writes.rs"]
mod ki_illegal_port_writes;

#[path = "sim_feature_completion/ki_continuous_dynamic_reads.rs"]
mod ki_continuous_dynamic_reads;

#[path = "sim_feature_completion/ki_simb_arrays_big.rs"]
mod ki_simb_arrays_big;
#[path = "sim_feature_completion/ki_simb_assoc_readmem.rs"]
mod ki_simb_assoc_readmem;
#[path = "sim_feature_completion/ki_simb_big_arrays_3.rs"]
mod ki_simb_big_arrays_3;
#[path = "sim_feature_completion/ki_simb_cells.rs"]
mod ki_simb_cells;
#[path = "sim_feature_completion/ki_simb_change_narrow.rs"]
mod ki_simb_change_narrow;
#[path = "sim_feature_completion/ki_simb_class_values.rs"]
mod ki_simb_class_values;
#[path = "sim_feature_completion/ki_simb_class_wide.rs"]
mod ki_simb_class_wide;
#[path = "sim_feature_completion/ki_simb_commit.rs"]
mod ki_simb_commit;
#[path = "sim_feature_completion/ki_simb_containers_3.rs"]
mod ki_simb_containers_3;
#[path = "sim_feature_completion/ki_simb_containers_boundary.rs"]
mod ki_simb_containers_boundary;
#[path = "sim_feature_completion/ki_simb_defects.rs"]
mod ki_simb_defects;
#[path = "sim_feature_completion/ki_simb_defects_10.rs"]
mod ki_simb_defects_10;
#[path = "sim_feature_completion/ki_simb_defects_11.rs"]
mod ki_simb_defects_11;
#[path = "sim_feature_completion/ki_simb_defects_12.rs"]
mod ki_simb_defects_12;
#[path = "sim_feature_completion/ki_simb_defects_13.rs"]
mod ki_simb_defects_13;
#[path = "sim_feature_completion/ki_simb_defects_14.rs"]
mod ki_simb_defects_14;
#[path = "sim_feature_completion/ki_simb_defects_15.rs"]
mod ki_simb_defects_15;
#[path = "sim_feature_completion/ki_simb_defects_16.rs"]
mod ki_simb_defects_16;
#[path = "sim_feature_completion/ki_simb_defects_2.rs"]
mod ki_simb_defects_2;
#[path = "sim_feature_completion/ki_simb_defects_3.rs"]
mod ki_simb_defects_3;
#[path = "sim_feature_completion/ki_simb_defects_4.rs"]
mod ki_simb_defects_4;
#[path = "sim_feature_completion/ki_simb_defects_5.rs"]
mod ki_simb_defects_5;
#[path = "sim_feature_completion/ki_simb_defects_6.rs"]
mod ki_simb_defects_6;
#[path = "sim_feature_completion/ki_simb_defects_7.rs"]
mod ki_simb_defects_7;
#[path = "sim_feature_completion/ki_simb_defects_8.rs"]
mod ki_simb_defects_8;
#[path = "sim_feature_completion/ki_simb_defects_9.rs"]
mod ki_simb_defects_9;
#[path = "sim_feature_completion/ki_simb_desc_arrays.rs"]
mod ki_simb_desc_arrays;
#[path = "sim_feature_completion/ki_simb_desc_arrays_2.rs"]
mod ki_simb_desc_arrays_2;
#[path = "sim_feature_completion/ki_simb_fanout.rs"]
mod ki_simb_fanout;
#[path = "sim_feature_completion/ki_simb_fuse.rs"]
mod ki_simb_fuse;
#[path = "sim_feature_completion/ki_simb_hybrid.rs"]
mod ki_simb_hybrid;
#[path = "sim_feature_completion/ki_simb_netarrays.rs"]
mod ki_simb_netarrays;
#[path = "sim_feature_completion/ki_simb_owners.rs"]
mod ki_simb_owners;
#[path = "sim_feature_completion/ki_simb_range_reads.rs"]
mod ki_simb_range_reads;
#[path = "sim_feature_completion/ki_simb_rows.rs"]
mod ki_simb_rows;
#[path = "sim_feature_completion/ki_simb_sampled.rs"]
mod ki_simb_sampled;
#[path = "sim_feature_completion/ki_simb_scopes.rs"]
mod ki_simb_scopes;
#[path = "sim_feature_completion/ki_simb_sibling.rs"]
mod ki_simb_sibling;

#[path = "sim_feature_completion/ki_simb_copy.rs"]
mod ki_simb_copy;
#[path = "sim_feature_completion/ki_simb_store.rs"]
mod ki_simb_store;

#[test]
fn component_fixture_integrity() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let output = sim_harness::run_command(
        std::process::Command::new("python3")
            .arg(root.join("scripts/check_sim_fixture_integrity.py"))
            .arg("--root")
            .arg(root),
        std::time::Duration::from_secs(60),
    )
    .expect("fixture checker requires Python 3");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
