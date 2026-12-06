use area_2d_ui::Area2DProbe;
use xrack_interpreter::Program;
use xrack_layout::{FrameCache, Interaction, Size};
use xrack_runtime::{Component, Length, Value};
use xrack_testing::FixedText;

#[test]
fn area_overlaps_follow_committed_layout_on_both_backends() -> Result<(), Box<dyn std::error::Error>>
{
    let preview = xrack_compiler::prepare_preview(
        include_str!("area-2d.xr"),
        "area-2d.xr",
        Default::default(),
    )?;
    let mut dynamic = Program::from_module(&preview.module)?.create("Area2DProbe")?;
    let mut native = Area2DProbe::new();
    let mut aot = FrameCache::default();
    let mut interpreter = FrameCache::default();
    let mut check = |native: &mut Area2DProbe,
                     dynamic: &mut xrack_interpreter::Instance,
                     [enters, exits, late]: [i64; 3]|
     -> Result<(), Box<dyn std::error::Error>> {
        settle(native, &mut aot);
        settle(dynamic, &mut interpreter);
        assert_eq!(
            [
                native.get_enters(),
                native.get_exits(),
                native.get_late_enters()
            ],
            [enters, exits, late]
        );
        for (name, value) in [("enters", enters), ("exits", exits), ("late-enters", late)] {
            assert_eq!(dynamic.get(name)?, Value::Int(value), "{name}");
        }
        if enters > 0 {
            assert_eq!(native.get_last_tag(), "rover");
            assert_eq!(dynamic.get("last-tag")?, Value::String("rover".into()));
            assert!(native.get_last_handle() > 0);
            assert!(matches!(dynamic.get("last-handle")?, Value::Int(handle) if handle > 0));
        }
        Ok(())
    };
    check(&mut native, &mut dynamic, [0, 0, 0])?;
    native.set_mover_x(Length(108.0));
    dynamic.set("mover-x", Length(108.0).into())?;
    check(&mut native, &mut dynamic, [0, 0, 0])?;
    native.set_mover_x(Length(115.0));
    dynamic.set("mover-x", Length(115.0).into())?;
    check(&mut native, &mut dynamic, [1, 0, 0])?;
    native.set_angle(118.0);
    dynamic.set("angle", Value::Float(118.0))?;
    check(&mut native, &mut dynamic, [1, 0, 0])?;
    native.set_mask(2);
    dynamic.set("mask", Value::Int(2))?;
    check(&mut native, &mut dynamic, [1, 1, 0])?;
    native.set_mask(1);
    dynamic.set("mask", Value::Int(1))?;
    check(&mut native, &mut dynamic, [2, 1, 0])?;
    native.set_present(false);
    dynamic.set("present", Value::Bool(false))?;
    check(&mut native, &mut dynamic, [2, 2, 0])?;

    // The first handler invalidates the pending enter for the second listener.
    native.set_close_on_enter(true);
    dynamic.set("close-on-enter", Value::Bool(true))?;
    native.set_present(true);
    dynamic.set("present", Value::Bool(true))?;
    check(&mut native, &mut dynamic, [3, 3, 0])?;
    assert!(!native.get_present());
    assert_eq!(dynamic.get("present")?, Value::Bool(false));
    assert_eq!(dynamic.take_error(), None);
    Ok(())
}

fn settle(ui: &mut impl Component, cache: &mut FrameCache) {
    let size = Size::new(100.0, 60.0);
    let input = Interaction::default();
    for _ in 0..12 {
        let frame = cache.prepare(ui.render_shared(), size, &input, |scene| {
            xrack_layout::prepare_scene_with_input(ui, scene, size, &mut FixedText, &input)
        });
        if xrack_runtime::dispatch_loader_events(ui, frame.scene()) {
            return;
        }
    }
    panic!("area overlap handlers did not settle");
}
