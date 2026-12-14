//! Exercise the original modules directly, without the preview fallback.
use controls::{AdaptiveListDetail, DamageMode, FollowCamera3D, GameHealth, GameRandom};
use std::path::Path;
use xrack::{Length, Point3D, Value};
use xrack_interpreter::{Instance, Program};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

fn original(file: &str, name: &str) -> Result<Instance> {
    let filename = format!("crates/xrack/ui/{file}.xr");
    let source = std::fs::read_to_string(&filename)?;
    let module = xrack_compiler::prepare_preview(&source, &filename, Default::default())?;
    Ok(Program::from_module(&module.module)?.create(name)?)
}

#[test]
fn controls_use_original_properties_and_navigation_callbacks() -> Result {
    let mut page = AdaptiveListDetail::new();
    let interpreted = original("adaptive_list_detail", "AdaptiveListDetail")?;
    for width in [480., 820., 320.] {
        page.set_viewport_width(Length(width));
        interpreted.set("viewport-width", Value::Length(Length(width)))?;
        assert_eq!(
            interpreted.get("expanded")?,
            Value::Bool(page.get_expanded())
        );
        page.invoke_show_detail();
        interpreted.invoke("show-detail", &[])?;
        assert_eq!(
            interpreted.get("detail-open")?,
            Value::Bool(page.get_detail_open())
        );
        page.invoke_show_list();
        interpreted.invoke("show-list", &[])?;
        assert_eq!(
            interpreted.get("detail-open")?,
            Value::Bool(page.get_detail_open())
        );
    }
    assert_eq!(interpreted.take_error(), None);
    Ok(())
}

#[test]
fn initialized_properties_and_derived_game_state_match_an_xr_instance() -> Result {
    let source = r#"
        import { GameHealth, DamageMode } from "health.xr";
        export component Probe inherits Window {
            health := GameHealth { spawn-health: 80; spawn-shield: 15; }
            public function hit(amount: int) -> int {
                let report = health.apply-damage(amount, DamageMode::ShieldFirst, "hit");
                report.remaining.health
            }
            public function advance(seconds: float) { health.advance(seconds); }
        }
    "#;
    let preview =
        xrack_compiler::prepare_preview(source, "crates/xrack/ui/probe.xr", Default::default())?;
    let live = Program::from_module(&preview.module)?.create("Probe")?;
    let mut direct = GameHealth::builder()
        .spawn_health(80)
        .spawn_shield(15)
        .build();
    for (seconds, amount) in [(0., 20), (0.1, 40), (1., 10), (0.5, 80)] {
        live.invoke("advance", &[Value::Float(seconds)])?;
        direct.invoke_advance(seconds);
        let report = direct.invoke_apply_damage(amount, DamageMode::ShieldFirst, "hit".into());
        assert_eq!(
            live.invoke("hit", &[Value::Int(amount)])?,
            Some(Value::Int(report.remaining.health))
        );
    }
    assert!(!direct.get_alive());
    Ok(())
}

#[test]
fn seeded_streams_and_3d_camera_match_the_interpreter() -> Result {
    let mut rng = GameRandom::builder().stream(17).build();
    let live = original("game_random", "GameRandom")?;
    live.set("stream", Value::Int(17))?;
    for seed in [0, 1, -3, i64::MAX] {
        rng.invoke_reset(seed);
        live.invoke("reset", &[Value::Int(seed)])?;
        for _ in 0..12 {
            assert_eq!(
                live.invoke("next", &[])?,
                Some(Value::Int(rng.invoke_next()))
            );
        }
    }
    let live = original("game3d", "FollowCamera3D")?;
    let mut camera = FollowCamera3D::new();
    for (i, p) in [Point3D::new(4., 1., 6.), Point3D::new(5., 1., 12.)]
        .into_iter()
        .enumerate()
    {
        live.set("target", Value::Point3D(p))?;
        camera.set_target(p);
        if i == 0 {
            live.invoke("snap", &[])?;
            camera.invoke_snap();
        } else {
            live.invoke("advance", &[Value::Float(0.04)])?;
            camera.invoke_advance(0.04);
        }
        assert_eq!(
            live.get("eye-position")?,
            Value::Point3D(camera.get_eye_position())
        );
        assert_eq!(live.get("view-yaw")?, Value::Float(camera.get_view_yaw()));
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn widget_selection_is_checked_and_includes_only_the_requested_public_api() -> Result {
    use xrack_compiler::widgets::{catalog, generate};
    let root = Path::new("crates/xrack/ui");
    let names = catalog(root)?;
    assert_eq!(names["GameHealth"], "health.xr");
    assert_eq!(names["Canvas2D"], "canvas.xr");
    assert!(!names.contains_key("ChartFrame"));
    for group in [
        vec![],
        vec!["ChartFrame".into()],
        vec!["GameHealth".into(), "GameHealth".into()],
    ] {
        assert!(generate(root, &group).is_err());
    }
    let source = generate(root, &["GameHealth".into()])?.to_string();
    assert!(source.contains("pub struct GameHealthBuilder"));
    assert!(!source.contains("pub struct GameHealthPool"));
    assert!(!source.contains("xrack_interpreter"));
    Ok(())
}
