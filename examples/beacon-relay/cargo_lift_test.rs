use std::time::{Duration, Instant};

use cargo_lift_ui::CargoLift;
use xrack_interpreter::{Instance, Program};
use xrack_layout::Point;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};
use xrack_runtime::{KeyEvent, Value};

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Pair {
    native: CargoLift,
    interpreted: Instance,
    scenes: [PreviewScene; 2],
    renderers: [Renderer; 2],
    time: Instant,
}

impl Pair {
    fn frame(&mut self) -> TestResult {
        self.time += Duration::from_nanos(16_666_667);
        for (scene, renderer) in self.scenes.iter_mut().zip(&mut self.renderers) {
            scene.advance_at(renderer, self.time);
        }
        for (name, expected) in [
            ("position", Value::Point2D(self.native.get_position())),
            ("aboard", Value::Bool(self.native.get_aboard())),
            ("won", Value::Bool(self.native.get_won())),
        ] {
            assert_eq!(self.interpreted.get(name)?, expected, "{name}");
        }
        assert_eq!(self.interpreted.take_error(), None);
        Ok(())
    }

    fn until(&mut self, condition: impl Fn(&CargoLift) -> bool) -> TestResult {
        for _ in 0..160 {
            self.frame()?;
            if condition(&self.native) {
                return Ok(());
            }
        }
        Err(format!(
            "Cargo Lift never reached the expected state at {:?}",
            self.native.get_position()
        )
        .into())
    }

    fn key(&mut self, key: &str, down: bool) {
        let event = KeyEvent {
            key: key.into(),
            ..Default::default()
        };
        for (scene, renderer) in self.scenes.iter_mut().zip(&mut self.renderers) {
            scene.keyboard(renderer, &event, down);
        }
    }

    fn compare_pixels(&mut self) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let [native, interpreted] = &mut self.scenes;
        let [native_renderer, interpreted_renderer] = &mut self.renderers;
        let frame = native.draw_prepared(native_renderer)?;
        assert!(
            frame == interpreted.draw_prepared(interpreted_renderer)?,
            "Cargo Lift backend draw mismatch"
        );
        Ok(frame.to_vec())
    }
}

#[test]
fn the_same_controls_board_ride_and_leave_the_lift_on_both_backends() -> TestResult {
    const PATH: &str = "examples/beacon-relay/cargo-lift.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("cargo-lift.xr"), PATH, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, PATH, None)?;
    let interpreted = program.create("CargoLift")?;
    let native = CargoLift::new();
    let weak = native.as_weak();
    let scenes = [
        PreviewScene::new(Box::new(native)),
        PreviewScene::new(Box::new(interpreted.clone())),
    ];
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut game = Pair {
        native: weak.upgrade().ok_or("Cargo Lift AOT window detached")?,
        interpreted,
        scenes,
        renderers: [
            Renderer::with_device(device.clone())?,
            Renderer::with_device(device)?,
        ],
        time: Instant::now(),
    };
    game.frame()?;
    for scene in &mut game.scenes {
        scene.click(Point { x: 170.0, y: 160.0 });
    }
    game.frame()?;
    game.key("ArrowRight", true);
    game.until(|app| app.get_position().x.0 >= 280.0)?;
    game.key("ArrowRight", false);
    game.key("ArrowUp", true);
    game.key("ArrowUp", false);
    game.until(CargoLift::get_aboard)?;
    let lower = game.native.get_position();
    let lower_frame = game.compare_pixels()?;

    game.key("e", true);
    game.key("e", false);
    game.until(|app| app.get_position().y.0 <= 83.0)?;
    let upper = game.native.get_position();
    assert!(game.native.get_aboard());
    assert!((upper.x.0 - lower.x.0 - 53.0).abs() < 0.01);
    assert!(
        game.compare_pixels()? != lower_frame,
        "the lift should visibly translate to the upper deck"
    );
    game.key("ArrowRight", true);
    game.until(CargoLift::get_won)?;
    assert!(!game.native.get_aboard());
    game.compare_pixels()?;
    Ok(())
}
