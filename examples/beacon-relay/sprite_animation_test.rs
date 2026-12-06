use std::time::{Duration, Instant};

use sprite_animation_ui::SpriteAnimationProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Component, Node, TimerQueue, Value};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn verify(native: &SpriteAnimationProbe, interpreted: &Instance) -> TestResult {
    for (name, value) in [
        ("clip", Value::String(native.get_clip().into())),
        ("frame", Value::Int(native.get_frame())),
        ("atlas-frame", Value::Int(native.get_atlas_frame())),
        ("progress", Value::Float(native.get_progress())),
        ("playing", Value::Bool(native.get_playing())),
        ("finishes", Value::Int(native.get_finishes())),
        ("loops", Value::Int(native.get_loops())),
        (
            "finished-clip",
            Value::String(native.get_finished_clip().into()),
        ),
        ("accepted", Value::Bool(native.get_accepted())),
    ] {
        assert_eq!(interpreted.get(name)?, value, "{name}");
    }
    if native.get_frame() >= 0 {
        for scene in [native.render_shared(), interpreted.render_shared()] {
            let sprite = find(&scene, "sprite").ok_or("missing prepared sprite")?;
            assert_eq!(sprite.int("frame-index"), Some(native.get_atlas_frame()));
        }
    }
    assert_eq!(interpreted.take_error(), None);
    Ok(())
}

fn find<'a>(node: &'a Node, id: &str) -> Option<&'a Node> {
    if node.element_id() == Some(id) {
        Some(node)
    } else {
        node.children.iter().find_map(|child| find(child, id))
    }
}

fn advance(native: &mut SpriteAnimationProbe, interpreted: &Instance, seconds: f64) -> TestResult {
    native.invoke_advance(seconds);
    interpreted.invoke("advance", &[seconds.into()])?;
    verify(native, interpreted)
}

#[test]
fn sprite_clips_keep_playback_and_callbacks_in_sync_on_both_backends() -> TestResult {
    const PATH: &str = "examples/beacon-relay/sprite-animation.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("sprite-animation.xr"),
        PATH,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, PATH, None)?;
    let interpreted = program.create("SpriteAnimationProbe")?;
    let mut native = SpriteAnimationProbe::new();
    verify(&native, &interpreted)?;
    assert_eq!(native.get_atlas_frame(), 2);

    advance(&mut native, &interpreted, 0.125)?;
    assert_eq!(native.get_progress(), 0.5);
    native.invoke_pause();
    interpreted.invoke("pause", &[])?;
    advance(&mut native, &interpreted, 10.0)?;
    assert_eq!(native.get_progress(), 0.5);
    assert!(!native.get_playing());

    native.invoke_seek(0.25);
    interpreted.invoke("seek", &[0.25.into()])?;
    verify(&native, &interpreted)?;
    assert_eq!(native.get_atlas_frame(), 0);
    assert_eq!(native.get_progress(), 0.0);
    native.invoke_resume();
    interpreted.invoke("resume", &[])?;
    advance(&mut native, &interpreted, 8.0)?;
    assert_eq!(native.get_atlas_frame(), 2);
    assert_eq!(native.get_loops(), 1);
    assert_eq!(native.get_finishes(), 0);

    native.invoke_play("broken".into());
    interpreted.invoke("play", &[Value::String("broken".into())])?;
    verify(&native, &interpreted)?;
    assert!(!native.get_accepted());
    assert_eq!(native.get_clip(), "walk");

    native.set_rate(-1.0);
    interpreted.set("rate", (-1.0).into())?;
    advance(&mut native, &interpreted, 0.75)?;
    assert_eq!(native.get_loops(), 2);
    assert_eq!(native.get_atlas_frame(), 3);
    assert_eq!(native.get_progress(), 1.0);
    native.invoke_play("hit".into());
    interpreted.invoke("play", &[Value::String("hit".into())])?;
    verify(&native, &interpreted)?;
    assert!(native.get_accepted());
    assert_eq!(native.get_atlas_frame(), 2);
    assert_eq!(native.get_frame(), 3);
    assert_eq!(native.get_progress(), 1.0);
    advance(&mut native, &interpreted, 0.75)?;
    assert_eq!(native.get_atlas_frame(), 1);
    advance(&mut native, &interpreted, 0.25)?;
    assert_eq!(native.get_atlas_frame(), 3);
    assert!(!native.get_playing());
    assert_eq!(native.get_finished_clip(), "hit");
    advance(&mut native, &interpreted, 2.0)?;
    assert_eq!(native.get_finishes(), 1);

    native.set_rate(1.0);
    interpreted.set("rate", 1.0.into())?;
    native.set_chain(true);
    interpreted.set("chain", true.into())?;
    native.invoke_play("hit".into());
    interpreted.invoke("play", &[Value::String("hit".into())])?;
    advance(&mut native, &interpreted, 1.0)?;
    assert_eq!(native.get_finishes(), 2);
    assert_eq!(native.get_clip(), "walk");
    assert!(native.get_playing());
    assert_eq!(
        native.get_atlas_frame(),
        2,
        "completion handler started the next clip"
    );

    native.set_rate(0.0);
    interpreted.set("rate", 0.0.into())?;
    advance(&mut native, &interpreted, 10.0)?;
    assert_eq!(native.get_atlas_frame(), 2);
    native.set_selection("hit".into());
    interpreted.set("selection", Value::String("hit".into()))?;
    verify(&native, &interpreted)?;
    assert_eq!(native.get_atlas_frame(), 3);
    native.invoke_stop();
    interpreted.invoke("stop", &[])?;
    verify(&native, &interpreted)?;
    assert!(!native.get_playing());

    native.set_selection("missing".into());
    interpreted.set("selection", Value::String("missing".into()))?;
    verify(&native, &interpreted)?;
    assert_eq!(native.get_atlas_frame(), -1);

    native.set_selection("blink".into());
    interpreted.set("selection", Value::String("blink".into()))?;
    native.set_rate(1.0);
    interpreted.set("rate", 1.0.into())?;
    native.set_automatic(true);
    interpreted.set("automatic", true.into())?;
    native.invoke_resume();
    interpreted.invoke("resume", &[])?;
    let start = Instant::now();
    let mut native_clock = TimerQueue::default();
    let mut interpreted_clock = TimerQueue::default();
    for now in [start, start + Duration::from_millis(250)] {
        frame(&native, &mut native_clock, now);
        frame(&interpreted, &mut interpreted_clock, now);
        verify(&native, &interpreted)?;
    }
    assert_eq!(
        native.get_atlas_frame(),
        0,
        "blank frames still advance the clock"
    );
    native.invoke_pause();
    interpreted.invoke("pause", &[])?;
    let next = start + Duration::from_millis(375);
    frame(&native, &mut native_clock, next);
    frame(&interpreted, &mut interpreted_clock, next);
    verify(&native, &interpreted)?;
    assert!(!native_clock.has_frame_animations() && !interpreted_clock.has_frame_animations());
    assert_eq!(native.get_atlas_frame(), 0);
    Ok(())
}

fn frame(component: &impl Component, clock: &mut TimerQueue, now: Instant) {
    let scene = component.render_shared();
    let registrations = find(&scene, "sprite").map_or_else(Vec::new, Node::timers);
    clock.sync(now, &registrations);
    for delivery in clock.frame_deliveries(now) {
        if clock.frame_delivery_is_current(&delivery) {
            delivery.fire();
        }
    }
}
