use std::time::{Duration, Instant};

use particles_2d_ui::Particles2DProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Color, Component, Length, Node, Point2D, TimerQueue, Value};

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[derive(Debug, PartialEq)]
struct ParticleDraw {
    tint: Color,
    bounds: [f32; 4],
    opacity: f32,
}

fn sample(ui: &impl Component) -> Vec<ParticleDraw> {
    fn collect(node: &Node, frame: &mut Vec<ParticleDraw>) {
        if let Some(tint) = node.color("background")
            && matches!(tint.0, 0x50d7a0ff | 0xffbd5fff | 0x7cd7f9ff)
        {
            frame.push(ParticleDraw {
                tint,
                bounds: ["x", "y", "width", "height"]
                    .map(|name| node.length(name).unwrap_or_default()),
                opacity: node.float("opacity").unwrap_or(1.0),
            });
        }
        for child in &node.children {
            collect(child, frame);
        }
    }
    let mut frame = Vec::new();
    collect(&ui.render_shared(), &mut frame);
    frame
}

fn instances() -> Result<(Particles2DProbe, Instance), Box<dyn std::error::Error>> {
    const SOURCE: &str = "examples/beacon-relay/particles-2d.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("particles-2d.xr"),
        SOURCE,
        Default::default(),
    )?;
    Ok((
        Particles2DProbe::new(),
        Program::from_module(&preview.module)?.create("Particles2DProbe")?,
    ))
}

fn parity(
    aot: &Particles2DProbe,
    interpreted: &Instance,
) -> Result<Vec<ParticleDraw>, Box<dyn std::error::Error>> {
    assert_eq!(interpreted.get("count")?, Value::Int(aot.get_count()));
    assert_eq!(interpreted.get("active")?, Value::Bool(aot.get_active()));
    assert_eq!(interpreted.get("drains")?, Value::Int(aot.get_drains()));
    let layout = sample(aot);
    assert_eq!(layout, sample(interpreted));
    assert_eq!(i64::try_from(layout.len())?, aot.get_count());
    assert_eq!(interpreted.take_error(), None);
    Ok(layout)
}

fn advance(aot: &mut Particles2DProbe, interpreted: &Instance, seconds: f64) -> TestResult {
    aot.invoke_advance(seconds);
    interpreted.invoke("advance", &[seconds.into()])?;
    Ok(())
}

fn fire(aot: &mut Particles2DProbe, interpreted: &Instance, x: f64, short: bool) -> TestResult {
    let at = Point2D::new(Length(x), Length(40.0));
    aot.invoke_fire(at, short);
    interpreted.invoke("fire", &[at.into(), short.into()])?;
    Ok(())
}

#[test]
fn seeded_bursts_reuse_state_and_expire_in_both_backends() -> TestResult {
    let (mut aot, interpreted) = instances()?;
    fire(&mut aot, &interpreted, 40.0, false)?;
    fire(&mut aot, &interpreted, 56.0, true)?;
    assert_eq!(parity(&aot, &interpreted)?.len(), 2);
    advance(&mut aot, &interpreted, 0.5)?;
    let surviving = parity(&aot, &interpreted)?;
    assert_eq!(
        surviving,
        [ParticleDraw {
            tint: Color(0x50d7a0ff),
            bounds: [46.0, 38.0, 8.0, 8.0],
            opacity: 0.5
        }]
    );
    advance(&mut aot, &interpreted, 0.5)?;
    advance(&mut aot, &interpreted, 0.5)?;
    assert!(parity(&aot, &interpreted)?.is_empty());
    assert_eq!(aot.get_drains(), 1);

    aot.set_capacity(2);
    interpreted.set("capacity", 2_i64.into())?;
    for x in [40.0, 56.0, 72.0] {
        fire(&mut aot, &interpreted, x, false)?;
    }
    let capped = parity(&aot, &interpreted)?;
    assert_eq!(
        capped.iter().map(|row| row.bounds[0]).collect::<Vec<_>>(),
        [51.0, 67.0]
    );

    aot.set_capacity(16);
    interpreted.set("capacity", 16_i64.into())?;
    let mut snapshots = Vec::new();
    for seed in [7_i64, 7, 42] {
        aot.set_seed(seed);
        interpreted.set("seed", seed.into())?;
        aot.invoke_reset();
        interpreted.invoke("reset", &[])?;
        aot.invoke_spray();
        interpreted.invoke("spray", &[])?;
        advance(&mut aot, &interpreted, 0.25)?;
        snapshots.push(parity(&aot, &interpreted)?);
    }
    assert_eq!(snapshots[0], snapshots[1]);
    assert_ne!(snapshots[0], snapshots[2]);
    Ok(())
}

#[test]
fn continuous_birth_times_do_not_depend_on_the_step_partition() -> TestResult {
    let (mut aot, interpreted) = instances()?;
    aot.set_emitting(true);
    interpreted.set("emitting", true.into())?;
    advance(&mut aot, &interpreted, 0.0625)?;
    assert!(parity(&aot, &interpreted)?.is_empty());
    advance(&mut aot, &interpreted, 0.1875)?;
    let split = parity(&aot, &interpreted)?;
    assert_eq!(split.len(), 2);
    assert_eq!(split[0].bounds, [67.75, 30.375, 9.5, 9.5]);
    assert_eq!(split[1].opacity, 1.0);
    aot.invoke_reset();
    interpreted.invoke("reset", &[])?;
    advance(&mut aot, &interpreted, 0.25)?;
    assert_eq!(parity(&aot, &interpreted)?, split);

    aot.invoke_reset();
    interpreted.invoke("reset", &[])?;
    aot.set_automatic(true);
    interpreted.set("automatic", true.into())?;
    let now = Instant::now();
    for ui in [&aot as &dyn Component, &interpreted] {
        let mut clock = TimerQueue::default();
        for at in [now, now + Duration::from_millis(250)] {
            let scene = ui.render_shared();
            let emitter = scene
                .children
                .iter()
                .find(|node| node.element_id() == Some("emitter"))
                .ok_or("particle emitter missing")?;
            clock.sync(at, &emitter.timers());
            assert!(clock.has_frame_animations());
            for delivery in clock.frame_deliveries(at) {
                if clock.frame_delivery_is_current(&delivery) {
                    delivery.fire();
                }
            }
        }
    }
    assert_eq!(parity(&aot, &interpreted)?, split);
    Ok(())
}
