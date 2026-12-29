//! The model C of a simulator fixture and its combinational member table, for
//! suites that check which processes are members and how they are evaluated.
use llg::core::compile::{compile_sources_checked, CompileOpts, OwnedSource};
use llg::core::db::Db;
use llg::sim::codegen::{generate_from_db_with_codegen_options, CodegenOptions};

/// The model C of the fixture `name` of `suite` (top `tb`) with `options`.
pub(crate) fn render(suite: &str, name: &str, options: CodegenOptions) -> String {
    let path = format!(
        "{}/tests/fixtures/sim/{suite}/{name}.sv",
        env!("CARGO_MANIFEST_DIR")
    );
    let source = std::fs::read_to_string(&path).expect("fixture source");
    let compiled = compile_sources_checked(
        &[OwnedSource::compilation_unit(format!("{name}.sv"), &source)],
        &CompileOpts {
            top: Some("tb".to_owned()),
            ..Default::default()
        },
    )
    .expect("valid fixture");
    let database = Db::from_slang(&compiled.snapshot).expect("owned database");
    generate_from_db_with_codegen_options(&database, &options)
        .expect("fixture emits C")
        .model_c
}

/// The member table rows of `c` (`llg_comb_members`): each row's label.
pub(crate) fn member_labels(c: &str) -> Vec<&str> {
    let table = c
        .split_once("llg_comb_members[")
        .map(|(_, rest)| &rest[..rest.find("};").unwrap_or(rest.len())])
        .unwrap_or("");
    table
        .lines()
        .filter(|row| row.trim_end().ends_with("u },"))
        .filter_map(|row| row.split("\"").nth(1))
        .collect()
}
