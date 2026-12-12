//! Frame base marks and temporaries (`Frame::frame_scopes`).
use super::super::regions::{FrameScopes, Temporaries, FRAME_END, STACK_TEMPORARIES_MAX};
use super::*;

fn context(model: &IrModel, value_backend: crate::sim::value_backend::ValueBackend) -> RCtx<'_> {
    RCtx {
        value_backend,
        model,
        effects: Box::leak(Box::new(crate::sim::execution::EffectSummaries::new(model))),
        func: None,
        sampled: false,
        activation_label: None,
        constants: None,
        sampled_reads: Box::leak(Box::default()),
    }
}

/// A frame that evaluates `width`-bit sums needing `slots` temporaries at
/// once, and ends its scopes at its exit.
fn render(frame: &mut Frame<'_, '_>, width: u32, slots: usize) {
    let mut held = Vec::new();
    for _ in 0..slots {
        held.push(
            frame
                .expression(&add(number(3, width), number(4, width), width))
                .unwrap(),
        );
    }
    for value in held {
        frame.discard(value);
    }
    frame.line("_llg_return: ;");
    frame.end_frame_scopes();
}

const COMPACT: crate::sim::value_backend::ValueBackend =
    crate::sim::value_backend::ValueBackend::Compact;

/// A model without the VPI catalog, whose frames may keep temporaries on the stack.
fn plain_model() -> IrModel {
    let mut model = IrModel::new("test".to_owned(), 1).unwrap();
    model.vpi_catalog = false;
    model
}

#[test]
fn plain_frames_without_owners_keep_temporaries_on_the_stack_and_take_no_mark() {
    let model = plain_model();
    let ctx = context(&model, COMPACT);
    for width in [8, 65, 300] {
        let mut frame = Frame::new(&ctx);
        render(&mut frame, width, 2);
        let slots = frame.temp_slots();
        assert!((2..=STACK_TEMPORARIES_MAX).contains(&slots));
        let prologue = frame.prologue();
        assert!(
            prologue.contains(&format!("sv4_t _llg_t[{slots}];")),
            "{prologue}"
        );
        assert!(prologue.contains("memset(_llg_t, 0, sizeof(_llg_t));"));
        assert!(!prologue.contains("llg_value_scope"), "{prologue}");
        let body = frame.body();
        // Every frame end releases what an early exit left, whatever the width.
        assert!(
            body.contains(&format!(
                "_llg_return: ;\n    sv4_destroy_array(_llg_t, {slots});\n"
            )),
            "{body}"
        );
        assert!(!body.contains("llg_value_scope"), "{body}");
    }
}

#[test]
fn a_frame_without_temporaries_or_owners_opens_no_scope() {
    let model = plain_model();
    let ctx = context(&model, COMPACT);
    let mut frame = Frame::new(&ctx);
    frame.line("_llg_return: ;");
    frame.end_frame_scopes();
    let prologue = frame.prologue();
    assert_eq!(prologue, "    sv4_t* _llg_t = NULL;\n    (void)_llg_t;\n");
    assert_eq!(frame.body(), "    _llg_return: ;\n");
}

#[test]
fn an_owner_anywhere_in_the_frame_keeps_its_base_mark() {
    let model = plain_model();
    let ctx = context(&model, COMPACT);
    // Directly in the frame, and inside a region that ends its own owners:
    // a return from inside the region still relies on the frame base.
    for nested in [false, true] {
        let mut frame = Frame::new(&ctx);
        let region = nested.then(|| frame.open_region("mark"));
        frame.line("llg_string_t* text = llg_value_scope_object(llg_value_scope_begin_object(sizeof(llg_string_t), NULL));");
        frame.line("if (fail) goto _llg_return;");
        if let Some(region) = region {
            frame.close_region(region);
        }
        frame.line("_llg_return: ;");
        frame.end_frame_scopes();
        assert!(frame.registers_owners());
        let prologue = frame.prologue();
        assert!(
            prologue.contains("llg_value_scope_t* _llg_frame_base = llg_value_scope_mark();"),
            "{prologue}"
        );
        assert!(frame
            .body()
            .contains(&format!("_llg_return: ;\n    {FRAME_END}\n")));
    }
}

#[test]
fn legacy_wide_lent_and_crowded_temporaries_keep_the_heap_scope() {
    let model = plain_model();
    let legacy = context(&model, crate::sim::value_backend::ValueBackend::Legacy);
    let mut frame = Frame::new(&legacy);
    render(&mut frame, 8, 1);
    assert_eq!(
        frame.frame_scopes(),
        FrameScopes {
            base: true,
            temporaries: Temporaries::Heap
        }
    );
    assert!(frame
        .prologue()
        .contains("llg_value_scope_begin_temporaries(1)"));
    assert!(frame.body().contains(FRAME_END));

    let ctx = context(&model, COMPACT);
    let mut frame = Frame::new(&ctx);
    render(&mut frame, 8, STACK_TEMPORARIES_MAX + 1);
    assert_eq!(frame.frame_scopes().temporaries, Temporaries::Heap);
    assert!(frame.frame_scopes().base);

    let vpi = IrModel::new("test".to_owned(), 1).unwrap();
    assert!(vpi.vpi_catalog);
    let ctx = context(&vpi, COMPACT);
    let mut frame = Frame::new(&ctx);
    render(&mut frame, 8, 1);
    assert_eq!(frame.frame_scopes().temporaries, Temporaries::Heap);
}

#[test]
fn borrowed_temporaries_follow_the_mark_the_renderer_chose() {
    let model = plain_model();
    let ctx = context(&model, COMPACT);
    let mut frame = Frame::new(&ctx);
    render(&mut frame, 8, 1);
    // A member function without owners: no mark, and its frame end is empty
    // (the runtime owns the temporaries).
    let prologue = frame.feed_prologue(frame.registers_owners()).unwrap();
    assert!(!prologue.contains("llg_value_scope"), "{prologue}");
    let body = frame.body();
    assert!(
        !body.contains("llg_value_scope") && !body.contains("sv4_destroy_array"),
        "{body}"
    );
}
