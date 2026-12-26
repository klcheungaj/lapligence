//! The in-line exact forms of narrow trees (`emit_c/owned/narrow/xforms.rs`)
//! against the exact routines in one model: generated with the audit on,
//! every form's result is also computed by the exact routines, and the model
//! stops at the first value or shape that differs. Outside `emit_c`, which
//! reads no semantic database (`tests/emit_decoupling.rs`).
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::sim::emit_c::narrow_audit;

const SOURCE: &str = include_str!("../../tests/fixtures/sim/narrow_values/unknown_forms.sv");
const EXPECTED: &str = include_str!("../../tests/fixtures/sim/narrow_values/unknown_forms.out");

/// The audited `model.c` of the fixture, whole (its units are not built):
/// the forms and, beside each, the exact routines and the check, whose
/// definition it gets after its runtime include.
fn audited_model(optimized: bool) -> String {
    use crate::core::compile::{compile_sources_checked, CompileOpts, OwnedSource};
    let generate = move || {
        let compiled = compile_sources_checked(
            &[OwnedSource::compilation_unit("unknown_forms.sv", SOURCE)],
            &CompileOpts {
                top: Some("tb".to_owned()),
                ..Default::default()
            },
        )
        .expect("the fixture compiles");
        let db = crate::core::db::Db::from_slang(&compiled.snapshot).expect("owned database");
        let options = crate::sim::codegen::CodegenOptions {
            optimization: if optimized {
                crate::sim::opt::OptConfig::default()
            } else {
                crate::sim::opt::OptConfig::none()
            },
            value_config: crate::sim::value_backend::ValueConfig::COMPACT_GMP,
            ..Default::default()
        };
        narrow_audit::audited(|| {
            crate::sim::codegen::generate_from_db_with_codegen_options(&db, &options)
        })
        .expect("the fixture generates")
    };
    let generated = crate::stack::run_pipeline(generate).expect("a pipeline thread");
    let include = "#include \"llg_rt.h\"\n";
    let at = generated
        .model_c
        .find(include)
        .expect("the model includes the runtime")
        + include.len();
    let mut model = generated.model_c;
    model.insert_str(at, narrow_audit::HELPER);
    model
}

#[test]
fn every_form_equals_the_exact_routines() {
    assert!(crate::sim::build::cmake_available(), "CMake is required");
    for optimized in [false, true] {
        let model = audited_model(optimized);
        // Every operator with a form, in every place a value goes.
        for form in [
            "LLG_NX_ARITH_B(",
            "LLG_NX_AND_B(",
            "LLG_NX_OR_B(",
            "LLG_NX_MUX_A(",
            "LLG_NX_WEQ_B(",
            "LLG_NX_LEQV_A(",
            "LLG_NX_RAND_A(",
            "LLG_NX_KNZ(",
            "LLG_NX_BIT(",
            "LLG_NX_WINDOW(",
            "LLG_NV_SHLV(",
            "LLG_NX_TRUE(",
            "llg_nv_put4(",
        ] {
            assert!(
                model.contains(form),
                "{form} missing (optimized {optimized})"
            );
        }
        let audits = model.matches("llg_nx_audit(&").count();
        assert!(
            audits > 200,
            "{audits} audited forms (optimized {optimized})"
        );
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let directory = std::env::temp_dir().join(format!(
            "llg-narrow-audit-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let run = (|| {
            let binary =
                crate::sim::build::build_model_cmake(&directory, &[("model.c", model.as_str())])
                    .map_err(|error| error.to_string())?;
            Command::new(&binary)
                .current_dir(&directory)
                .output()
                .map(crate::sim::build::model_output_to_lf)
                .map_err(|error| format!("run {}: {error}", binary.display()))
        })();
        let _ = std::fs::remove_dir_all(&directory);
        let output = run.unwrap_or_else(|error| panic!("optimized {optimized}: {error}"));
        assert!(
            output.status.success(),
            "optimized {optimized}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            EXPECTED,
            "optimized {optimized}"
        );
    }
}
