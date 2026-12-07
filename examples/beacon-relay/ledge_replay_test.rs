use std::{
    io::Cursor,
    time::{Duration, Instant},
};

use ledge_hop_ui::LedgeHop;
use xrack_interpreter::{Instance, Program};
use xrack_layout::Point;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};
use xrack_runtime::{KeyEvent, Point2D, Value};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[derive(Debug, PartialEq)]
struct State {
    position: Point2D,
    camera: Point2D,
    landings: i64,
    grounded: bool,
    wall: bool,
    won: bool,
    particles: i64,
}

struct PlaybackCheck {
    native: LedgeHop,
    interpreted: Instance,
    scenes: [PreviewScene; 2],
    renderers: [Renderer; 2],
    time: Instant,
}

impl PlaybackCheck {
    fn new() -> TestResult<Self> {
        const PATH: &str = "examples/beacon-relay/ledge-hop.xr";
        let preview = xrack_compiler::prepare_preview(
            include_str!("ledge-hop.xr"),
            PATH,
            Default::default(),
        )?;
        let (program, _) = Program::from_module_with_file_resources(&preview.module, PATH, None)?;
        let interpreted = program.create("LedgeHop")?;
        let native = LedgeHop::new();
        let weak = native.as_weak();
        let scenes = [
            PreviewScene::new(Box::new(native)),
            PreviewScene::new(Box::new(interpreted.clone())),
        ];
        let device = pollster::block_on(RenderDevice::request(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))?;
        Ok(Self {
            native: weak.upgrade().ok_or("AOT Ledge Hop detached")?,
            interpreted,
            scenes,
            renderers: [
                Renderer::with_device(device.clone())?,
                Renderer::with_device(device)?,
            ],
            time: Instant::now(),
        })
    }

    fn frame(&mut self) -> TestResult<State> {
        self.time += Duration::from_nanos(16_666_667);
        for (scene, renderer) in self.scenes.iter_mut().zip(&mut self.renderers) {
            scene.advance_at(renderer, self.time);
        }
        let state = State {
            position: self.native.get_player_position(),
            camera: self.native.get_camera_center(),
            landings: self.native.get_landings(),
            grounded: self.native.get_grounded(),
            wall: self.native.get_wall(),
            won: self.native.get_won(),
            particles: self.native.get_effect_particles(),
        };
        for (name, expected) in [
            ("player-position", Value::Point2D(state.position)),
            ("camera-center", Value::Point2D(state.camera)),
            ("landings", Value::Int(state.landings)),
            ("grounded", Value::Bool(state.grounded)),
            ("wall", Value::Bool(state.wall)),
            ("won", Value::Bool(state.won)),
            ("effect-particles", Value::Int(state.particles)),
            ("replay-ticks", Value::Int(self.native.get_replay_ticks())),
            ("replay-cursor", Value::Int(self.native.get_replay_cursor())),
        ] {
            assert_eq!(self.interpreted.get(name)?, expected, "{name}");
        }
        assert_eq!(self.interpreted.take_error(), None);
        Ok(state)
    }

    fn click(&mut self, x: f32, y: f32) {
        for scene in &mut self.scenes {
            scene.click(Point { x, y });
        }
    }

    fn key(&mut self, name: &str, pressed: bool) {
        let event = KeyEvent {
            key: name.into(),
            ..Default::default()
        };
        for (scene, renderer) in self.scenes.iter_mut().zip(&mut self.renderers) {
            scene.keyboard(renderer, &event, pressed);
        }
    }

    fn record_until(
        &mut self,
        tape: &mut Vec<State>,
        condition: impl Fn(&State) -> bool,
    ) -> TestResult {
        for _ in 0..210 {
            let state = self.frame()?;
            let count = usize::try_from(self.native.get_replay_ticks())?;
            let finished = condition(&state);
            if count > tape.len() {
                assert_eq!(
                    count,
                    tape.len() + 1,
                    "schedule must submit one fixed step per frame"
                );
                tape.push(state);
            }
            if finished {
                return Ok(());
            }
        }
        Err("expected game state did not occur while recording".into())
    }

    fn viewport(&mut self) -> TestResult<Vec<u8>> {
        let [aot, interpreted] = &mut self.scenes;
        let [native_renderer, interpreted_renderer] = &mut self.renderers;
        let image = aot.draw_prepared(native_renderer)?;
        assert!(
            image == interpreted.draw_prepared(interpreted_renderer)?,
            "backend drawing differs"
        );
        let mut reader = png::Decoder::new(Cursor::new(image)).read_info()?;
        let mut pixels = vec![0; 620 * 418 * 4];
        let info = reader.next_frame(&mut pixels)?;
        assert_eq!(
            (info.width, info.height, info.color_type),
            (620, 418, png::ColorType::Rgba)
        );
        Ok((82..338)
            .flat_map(|y| {
                pixels[(620 * y + 22) * 4..(620 * y + 598) * 4]
                    .iter()
                    .copied()
            })
            .collect())
    }
}

#[test]
fn ledge_hop_replays_the_same_fixed_steps_and_finish_frame() -> TestResult {
    let mut game = PlaybackCheck::new()?;
    game.frame()?;
    game.click(458.0, 29.0);
    let mut recorded = Vec::new();
    game.record_until(&mut recorded, |state| state.landings == 1)?;
    game.key("ArrowUp", true);
    game.key("ArrowUp", false);
    game.record_until(&mut recorded, |state| {
        state.grounded && state.position.y.0 < 150.0
    })?;
    game.key("ArrowDown", true);
    game.key("ArrowDown", false);
    game.record_until(&mut recorded, |state| {
        state.grounded && state.position.y.0 > 175.0
    })?;
    game.key("ArrowRight", true);
    game.record_until(&mut recorded, |state| state.wall)?;
    game.key("ArrowUp", true);
    game.key("ArrowUp", false);
    game.record_until(&mut recorded, |state| state.won)?;
    game.key("ArrowRight", false);
    let recorded_finish = game.viewport()?;

    game.click(553.0, 29.0);
    let mut checked = 0;
    for _ in 0..recorded.len() + 20 {
        let state = game.frame()?;
        let cursor = usize::try_from(game.native.get_replay_cursor())?;
        if cursor > checked {
            assert_eq!(cursor, checked + 1);
            assert_eq!(state, recorded[checked], "fixed step {cursor}");
            checked = cursor;
        }
        if checked == recorded.len() {
            break;
        }
    }
    assert_eq!(checked, recorded.len());
    assert!(game.native.get_won());
    assert!(
        game.viewport()? == recorded_finish,
        "replayed finish differs in the gameplay viewport"
    );
    Ok(())
}
